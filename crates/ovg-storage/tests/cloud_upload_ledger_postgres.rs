//! ADR-010 cloud upload ledger (0078/0079) and raster publication (0080) against real PostGIS,
//! RLS and the transfer project guard.
//!
//! Always ignored: needs a DISPOSABLE database migrated through 0080 (never live data) and
//! OVG085_TEST_ISOLATED=1. Variables (all OVG085_TEST_*):
//! - RUNTIME_URL: `openvietgis_runtime` connection; MIGRATION_URL: an owner role that bypasses
//!   row security on the scratch database (it sets quota limits, which the runtime never can).
//!
//! Each test seeds its own organization, projects and viewer using canonical identity and invitation APIs.
//! No quota reset or session deletion is needed.
//!
//! cargo test -p ovg-storage --test cloud_upload_ledger_postgres -- --ignored --test-threads=1
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use ovg_storage::migrations::RevisionSet;
use ovg_storage::transfers::cloud_uploads::{
    key_prefix, BeginUpload, Begun, CloudUpload, DeclaredPart, ListCursor, UploadState,
    MIN_PART_BYTES,
};
use ovg_storage::transfers::{TransferError, TransferScope};
use ovg_storage::{DbPool, DbPoolConfig};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

fn env(name: &str) -> String {
    assert_eq!(
        std::env::var("OVG085_TEST_ISOLATED").as_deref(),
        Ok("1"),
        "never run against production data"
    );
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

struct Fixture {
    pool: DbPool,
    ids: std::collections::HashMap<&'static str, Uuid>,
}

impl Fixture {
    fn id(&self, name: &str) -> Uuid {
        self.ids[name]
    }

    async fn scope(
        &self,
        org: &str,
        project: &str,
        actor: &str,
        write: bool,
    ) -> Result<TransferScope<'_>, TransferError> {
        TransferScope::open(
            &self.pool,
            self.id(org),
            self.id(project),
            self.id(actor),
            self.id(&format!("{actor}_SESSION")),
            write,
        )
        .await
    }

    async fn admin(&self, project: &str) -> TransferScope<'_> {
        self.scope("ORG", project, "ADMIN", true).await.unwrap()
    }

    fn object_key(&self, project: &str) -> String {
        format!(
            "{}artifacts/{}/v1/ortho.tif",
            key_prefix(self.id("ORG"), self.id(project)),
            Uuid::new_v4().simple()
        )
    }

    async fn begin(
        &self,
        project: &str,
        key: &str,
        object: &str,
        parts: &[DeclaredPart],
        ttl_seconds: i64,
    ) -> Result<Begun, TransferError> {
        let mut scope = self.admin(project).await;
        let begun = scope
            .cloud_upload_begin(&BeginUpload {
                id: Uuid::new_v4(),
                idempotency_key: key,
                filename: "ortho.tif",
                object_key: object,
                parts,
                ttl_seconds,
            })
            .await?;
        scope.commit().await?;
        Ok(begun)
    }
}

async fn fixture() -> Fixture {
    use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
    use ovg_storage::tenancy::{InvitationInput, InvitationProof, InvitationResult, TenantTx};
    use serde_json::json;
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let tag = Uuid::new_v4().simple().to_string();
    let issuer = format!("https://idm.cloud-ledger.test/{tag}");
    async fn login(pool: &DbPool, issuer: &str, subject: &str) -> (Uuid, Uuid) {
        let claims = ExternalIdentityClaims {
            issuer: issuer.into(),
            subject: subject.into(),
            display_name: format!("Cloud QA {subject}"),
            email: None,
            email_verified: false,
        };
        let Ok(login) = complete_oidc_login(pool, &claims, 3600, true).await else {
            panic!("cloud QA login failed");
        };
        (login.user_id, login.session_id)
    }
    let (a, a_session) = login(&pool, &issuer, "owner").await;
    let (b, b_session) = login(&pool, &issuer, "viewer").await;
    let (c, c_session) = login(&pool, &issuer, "other-owner").await;
    let mut tx = TenantTx::begin(&pool, a, a_session, "Cloud QA owner")
        .await
        .unwrap();
    let (org, _) = tx
        .create_organization("Cloud ledger QA", &format!("cloud-{}", &tag[..12]))
        .await
        .unwrap();
    let p1 = tx
        .create_project(org.id, None, "Project one", "project-one")
        .await
        .unwrap();
    let p2 = tx
        .create_project(org.id, None, "Project two", "project-two")
        .await
        .unwrap();
    let input = InvitationInput::parse(json!({
        "target": {"kind":"user", "user_id":b}, "organization_role":"member",
        "resource_grant":{"scope_kind":"project","workspace_id":null,"project_id":p1.id,"role":"viewer"},
        "expires_at":(ovg_core::Timestamp::now()+ovg_core::timestamp::Duration::hours(1)).to_rfc3339(),
    }).to_string().as_bytes()).unwrap();
    let invite = tx.issue_invitation(org.id, input).await.unwrap();
    tx.commit().await.unwrap();
    let proof = InvitationProof::parse(
        json!({"organization_id":org.id,"invitation_id":invite["id"],"secret":invite["secret"]})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let mut tx = TenantTx::begin(&pool, b, b_session, "Cloud QA viewer")
        .await
        .unwrap();
    assert!(matches!(
        tx.accept_invitation(&proof, b_session).await.unwrap(),
        InvitationResult::Accepted(_)
    ));
    tx.commit().await.unwrap();
    let mut tx = TenantTx::begin(&pool, c, c_session, "Cloud QA other owner")
        .await
        .unwrap();
    let (other, _) = tx
        .create_organization("Cloud ledger other QA", &format!("other-{}", &tag[..12]))
        .await
        .unwrap();
    let other_project = tx
        .create_project(other.id, None, "Other project", "other-project")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    Fixture {
        pool,
        ids: [
            ("ORG", org.id),
            ("PROJECT", p1.id),
            ("PROJECT_2", p2.id),
            ("ADMIN", a),
            ("ADMIN_SESSION", a_session),
            ("VIEWER", b),
            ("VIEWER_SESSION", b_session),
            ("OTHER_ORG", other.id),
            ("OTHER_PROJECT", other_project.id),
            ("OTHER_ADMIN", c),
            ("OTHER_ADMIN_SESSION", c_session),
        ]
        .into_iter()
        .collect(),
    }
}

async fn owner() -> PgConnection {
    PgConnection::connect(&env("MIGRATION_URL")).await.unwrap()
}

/// Server-managed limit; each test has its own newly created organization.
async fn set_quota(org: Uuid, limit: i64) {
    sqlx::query(
        "INSERT INTO transfers.cloud_quotas (organization_id, limit_bytes) VALUES ($1, $2)",
    )
    .bind(org)
    .bind(limit)
    .execute(&mut owner().await)
    .await
    .unwrap();
}

async fn usage(org: Uuid) -> (i64, i64) {
    sqlx::query_as("SELECT reserved_bytes, committed_bytes FROM transfers.cloud_quotas WHERE organization_id = $1")
        .bind(org).fetch_one(&mut owner().await).await.unwrap()
}

fn part(number: u32, size: u64) -> DeclaredPart {
    DeclaredPart {
        number,
        size,
        checksum_sha256: base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(number.to_be_bytes())),
    }
}

fn code(error: TransferError) -> (u16, String) {
    match error {
        TransferError::Coded { status, code, .. } => (status, code.to_owned()),
        TransferError::Detail { status, .. } => (status, "detail".to_owned()),
        other => panic!("unexpected error {other:?}"),
    }
}

fn created(begun: Begun) -> CloudUpload {
    match begun {
        Begun::Created(upload) => upload,
        Begun::Replayed(_) => panic!("expected a new session"),
    }
}

fn fresh_key() -> String {
    format!("k-{}", Uuid::new_v4().simple())
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn concurrent_reservations_across_projects_never_exceed_the_org_limit() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    let six = 6 * 1024 * 1024;
    set_quota(org, 10 * 1024 * 1024).await;
    let (first, second) = (
        fixture.object_key("PROJECT"),
        fixture.object_key("PROJECT_2"),
    );
    let (first_key, second_key) = (fresh_key(), fresh_key());
    let first_parts = [part(1, six)];
    let second_parts = [part(1, six)];
    let (a, b) = tokio::join!(
        fixture.begin("PROJECT", &first_key, &first, &first_parts, 600),
        fixture.begin("PROJECT_2", &second_key, &second, &second_parts, 600),
    );
    let (ok, refused): (Vec<_>, Vec<_>) = [a, b].into_iter().partition(Result::is_ok);
    assert_eq!((ok.len(), refused.len()), (1, 1));
    let refused = refused.into_iter().next().unwrap().unwrap_err();
    assert_eq!(code(refused), (413, "CLOUD_QUOTA_EXCEEDED".to_owned()));
    assert_eq!(usage(org).await, (i64::try_from(six).unwrap(), 0));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn oversize_and_disabled_organizations_fail_closed() {
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 100).await;
    let refused = fixture
        .begin(
            "PROJECT",
            &fresh_key(),
            &fixture.object_key("PROJECT"),
            &[part(1, 101)],
            600,
        )
        .await
        .unwrap_err();
    assert_eq!(code(refused), (413, "CLOUD_QUOTA_EXCEEDED".to_owned()));
    assert_eq!(usage(fixture.id("ORG")).await, (0, 0));

    // No counter row: cloud storage is disabled for the second tenant.
    let mut other = fixture
        .scope("OTHER_ORG", "OTHER_PROJECT", "OTHER_ADMIN", true)
        .await
        .unwrap();
    let object = format!(
        "{}artifacts/{}/v1/a.tif",
        key_prefix(fixture.id("OTHER_ORG"), fixture.id("OTHER_PROJECT")),
        Uuid::new_v4().simple()
    );
    let refused = other
        .cloud_upload_begin(&BeginUpload {
            id: Uuid::new_v4(),
            idempotency_key: "k",
            filename: "a.tif",
            object_key: &object,
            parts: &[part(1, 1)],
            ttl_seconds: 600,
        })
        .await
        .unwrap_err();
    assert_eq!(code(refused), (403, "CLOUD_STORAGE_DISABLED".to_owned()));

    // A key outside the scope's own project is refused before any reservation.
    let mut scope = fixture.admin("PROJECT").await;
    let refused = scope
        .cloud_upload_begin(&BeginUpload {
            id: Uuid::new_v4(),
            idempotency_key: &fresh_key(),
            filename: "a.tif",
            object_key: &fixture.object_key("PROJECT_2"),
            parts: &[part(1, 1)],
            ttl_seconds: 600,
        })
        .await
        .unwrap_err();
    assert_eq!(code(refused), (422, "INVALID_STORAGE_KEY".to_owned()));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn idempotent_retries_charge_once_and_mismatches_never_overwrite() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    set_quota(org, 1000).await;
    let key = fresh_key();
    let object = fixture.object_key("PROJECT");
    let first = created(
        fixture
            .begin("PROJECT", &key, &object, &[part(1, 100)], 600)
            .await
            .unwrap(),
    );
    assert_eq!(first.state, UploadState::Pending);
    // A retry with a new session ID and object key replays the original session.
    let replay = fixture
        .begin(
            "PROJECT",
            &key,
            &fixture.object_key("PROJECT"),
            &[part(1, 100)],
            600,
        )
        .await
        .unwrap();
    assert_eq!(replay, Begun::Replayed(first.clone()));
    assert_eq!(usage(org).await, (100, 0));

    let mismatch = fixture
        .begin(
            "PROJECT",
            &key,
            &fixture.object_key("PROJECT"),
            &[part(1, 101)],
            600,
        )
        .await
        .unwrap_err();
    assert_eq!(code(mismatch), (409, "IDEMPOTENCY_KEY_REUSED".to_owned()));

    // The same object key under a new idempotency key is never overwritten, and the failed
    // attempt's reservation rolls back with it.
    let overwrite = fixture
        .begin("PROJECT", &fresh_key(), &object, &[part(1, 5)], 600)
        .await
        .unwrap_err();
    assert_eq!(code(overwrite), (409, "OBJECT_KEY_EXISTS".to_owned()));
    assert_eq!(usage(org).await, (100, 0));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn other_members_projects_and_tenants_never_see_or_change_a_session() {
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    let upload = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, 10)],
                600,
            )
            .await
            .unwrap(),
    );

    // Another member of the same organization: read scope sees nothing, write is refused.
    let mut viewer = fixture
        .scope("ORG", "PROJECT", "VIEWER", false)
        .await
        .unwrap();
    assert_eq!(
        code(viewer.cloud_upload(upload.id).await.unwrap_err()),
        (404, "CLOUD_UPLOAD_NOT_FOUND".to_owned())
    );
    drop(viewer);
    let refused = fixture.scope("ORG", "PROJECT", "VIEWER", true).await.err();
    assert_eq!(refused.map(|e| code(e).0), Some(403));

    // The same actor through another project of the organization.
    let mut elsewhere = fixture.admin("PROJECT_2").await;
    assert_eq!(
        code(elsewhere.cloud_upload(upload.id).await.unwrap_err()),
        (404, "CLOUD_UPLOAD_NOT_FOUND".to_owned())
    );
    assert_eq!(
        code(
            elsewhere
                .cloud_upload_aborting(upload.id, upload.revision)
                .await
                .unwrap_err()
        ),
        (404, "CLOUD_UPLOAD_NOT_FOUND".to_owned())
    );
    drop(elsewhere);

    // Another tenant: its own scope sees nothing, and it cannot open this project at all.
    let mut other = fixture
        .scope("OTHER_ORG", "OTHER_PROJECT", "OTHER_ADMIN", false)
        .await
        .unwrap();
    assert_eq!(
        code(other.cloud_upload(upload.id).await.unwrap_err()),
        (404, "CLOUD_UPLOAD_NOT_FOUND".to_owned())
    );
    drop(other);
    let foreign = TransferScope::open(
        &fixture.pool,
        fixture.id("ORG"),
        fixture.id("PROJECT"),
        fixture.id("OTHER_ADMIN"),
        fixture.id("OTHER_ADMIN_SESSION"),
        false,
    )
    .await;
    assert!(foreign.is_err());

    let mut own = fixture.admin("PROJECT").await;
    assert_eq!(own.cloud_upload(upload.id).await.unwrap(), upload);
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn a_rolled_back_begin_reserves_nothing_and_leaves_no_session() {
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    let mut scope = fixture.admin("PROJECT").await;
    let upload = created(
        scope
            .cloud_upload_begin(&BeginUpload {
                id: Uuid::new_v4(),
                idempotency_key: &fresh_key(),
                filename: "ortho.tif",
                object_key: &fixture.object_key("PROJECT"),
                parts: &[part(1, 10)],
                ttl_seconds: 600,
            })
            .await
            .unwrap(),
    );
    drop(scope); // rollback
    assert_eq!(usage(fixture.id("ORG")).await, (0, 0));
    let mut scope = fixture.admin("PROJECT").await;
    assert_eq!(
        code(scope.cloud_upload(upload.id).await.unwrap_err()),
        (404, "CLOUD_UPLOAD_NOT_FOUND".to_owned())
    );
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn expired_unknown_outcomes_stay_reserved_until_verified_cleanup() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    set_quota(org, 1000).await;
    // Provider create outcome unknown (still pending) and an uploading session.
    let pending = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, 30)],
                1,
            )
            .await
            .unwrap(),
    );
    let uploading = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, 70)],
                1,
            )
            .await
            .unwrap(),
    );
    let mut scope = fixture.admin("PROJECT").await;
    let uploading = scope
        .cloud_upload_started(uploading.id, uploading.revision, "up-1")
        .await
        .unwrap();
    // A retry of the same step is idempotent.
    assert_eq!(
        scope
            .cloud_upload_started(uploading.id, uploading.revision - 1, "up-1")
            .await
            .unwrap(),
        uploading
    );
    scope.commit().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let mut scope = fixture.admin("PROJECT").await;
    for refused in [
        scope
            .cloud_upload_started(pending.id, pending.revision, "late")
            .await
            .unwrap_err(),
        scope
            .cloud_upload_completing(uploading.id, uploading.revision)
            .await
            .unwrap_err(),
    ] {
        assert_eq!(code(refused), (409, "CLOUD_UPLOAD_EXPIRED".to_owned()));
    }
    drop(scope);
    // Expiry alone frees nothing.
    assert_eq!(usage(org).await, (100, 0));

    let mut scope = fixture.admin("PROJECT").await;
    let aborting = scope
        .cloud_upload_aborting(uploading.id, uploading.revision)
        .await
        .unwrap();
    assert_eq!(aborting.state, UploadState::Aborting);
    scope.commit().await.unwrap();
    assert_eq!(usage(org).await, (100, 0));

    // Released only after the caller verified provider cleanup; a retry releases once.
    let mut scope = fixture.admin("PROJECT").await;
    let released = scope
        .cloud_upload_released(aborting.id, aborting.revision)
        .await
        .unwrap();
    assert_eq!(released.state, UploadState::Released);
    assert_eq!(
        scope
            .cloud_upload_released(aborting.id, aborting.revision)
            .await
            .unwrap(),
        released
    );
    scope.commit().await.unwrap();
    assert_eq!(usage(org).await, (30, 0));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn committed_bytes_move_once_and_stay_charged() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    let total = MIN_PART_BYTES + 3;
    let total_i64 = i64::try_from(total).unwrap();
    set_quota(org, total_i64 + 10).await;
    let upload = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, MIN_PART_BYTES), part(2, 3)],
                600,
            )
            .await
            .unwrap(),
    );
    let mut scope = fixture.admin("PROJECT").await;
    let upload = scope
        .cloud_upload_started(upload.id, upload.revision, "up-2")
        .await
        .unwrap();
    // A stale revision is a conflict, not a silent overwrite.
    assert_eq!(
        code(
            scope
                .cloud_upload_completing(upload.id, upload.revision - 1)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_CONFLICT".to_owned())
    );
    let upload = scope
        .cloud_upload_completing(upload.id, upload.revision)
        .await
        .unwrap();
    assert_eq!(
        code(
            scope
                .cloud_upload_committed(upload.id, upload.revision, total - 1, None)
                .await
                .unwrap_err()
        ),
        (422, "UPLOAD_INTEGRITY_FAILED".to_owned())
    );
    let committed = scope
        .cloud_upload_committed(upload.id, upload.revision, total, Some("\"m-2\""))
        .await
        .unwrap();
    assert_eq!(committed.state, UploadState::Committed);
    assert_eq!(committed.committed_etag.as_deref(), Some("\"m-2\""));
    // A retried commit neither double-counts nor changes anything.
    assert_eq!(
        scope
            .cloud_upload_committed(upload.id, upload.revision, total, Some("\"m-2\""))
            .await
            .unwrap(),
        committed
    );
    // A replay claiming another verified ETag is a conflict, not success.
    assert_eq!(
        code(
            scope
                .cloud_upload_committed(upload.id, upload.revision, total, Some("\"other\""))
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_CONFLICT".to_owned())
    );
    assert_eq!(
        code(
            scope
                .cloud_upload_aborting(committed.id, committed.revision)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_CONFLICT".to_owned())
    );
    scope.commit().await.unwrap();
    assert_eq!(usage(org).await, (0, total_i64));

    // Committed bytes keep counting against the limit.
    let refused = fixture
        .begin(
            "PROJECT_2",
            &fresh_key(),
            &fixture.object_key("PROJECT_2"),
            &[part(1, 11)],
            600,
        )
        .await
        .unwrap_err();
    assert_eq!(code(refused), (413, "CLOUD_QUOTA_EXCEEDED".to_owned()));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn provider_create_and_complete_claims_are_fenced() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    set_quota(org, 1000).await;
    let pending = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, 10)],
                600,
            )
            .await
            .unwrap(),
    );
    let mut scope = fixture.admin("PROJECT").await;
    let claimed = scope.cloud_upload_claim_create(pending.id).await.unwrap();
    assert_eq!(claimed.revision, pending.revision + 1);
    scope.commit().await.unwrap();

    let mut scope = fixture.admin("PROJECT").await;
    assert_eq!(
        code(
            scope
                .cloud_upload_claim_create(pending.id)
                .await
                .unwrap_err()
        )
        .0,
        409
    );
    assert_eq!(
        code(
            scope
                .cloud_upload_aborting(claimed.id, claimed.revision)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_OUTCOME_UNKNOWN".to_owned())
    );
    let started = scope
        .cloud_upload_started(claimed.id, claimed.revision, "qa-provider-id")
        .await
        .unwrap();
    let completing = scope
        .cloud_upload_claim_complete(started.id, started.revision)
        .await
        .unwrap();
    scope.commit().await.unwrap();

    let mut scope = fixture.admin("PROJECT").await;
    assert_eq!(
        code(
            scope
                .cloud_upload_claim_complete(started.id, started.revision)
                .await
                .unwrap_err()
        )
        .0,
        409
    );
    assert_eq!(
        code(
            scope
                .cloud_upload_aborting(completing.id, completing.revision)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_OUTCOME_UNKNOWN".to_owned())
    );
    scope.commit().await.unwrap();
    assert_eq!(usage(org).await, (10, 0));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn listing_pages_own_sessions_newest_first_and_hides_everyone_elses() {
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        let begun = fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &[part(1, 1)],
                600,
            )
            .await
            .unwrap();
        ids.push(created(begun).id);
    }
    ids.reverse();

    let mut scope = fixture.admin("PROJECT").await;
    let (first, next) = scope.cloud_upload_list(2, None).await.unwrap();
    assert_eq!(
        first.iter().map(|s| s.id).collect::<Vec<_>>(),
        ids[..2].to_vec()
    );
    let next = next.expect("a second page");
    // The cursor survives its opaque wire form.
    let next = ListCursor::decode(&next.encode()).unwrap();
    let (second, last) = scope.cloud_upload_list(2, Some(next)).await.unwrap();
    assert_eq!(
        second.iter().map(|s| s.id).collect::<Vec<_>>(),
        ids[2..].to_vec()
    );
    assert!(last.is_none());
    assert!(second
        .iter()
        .all(|s| s.part_count == 1 && s.state == UploadState::Pending));
    // Oversized requests are clamped, never unbounded.
    assert_eq!(
        scope
            .cloud_upload_list(u32::MAX, None)
            .await
            .unwrap()
            .0
            .len(),
        3
    );
    drop(scope);

    // Another member, the same actor in another project, and another tenant see nothing.
    let mut viewer = fixture
        .scope("ORG", "PROJECT", "VIEWER", false)
        .await
        .unwrap();
    assert!(viewer
        .cloud_upload_list(100, None)
        .await
        .unwrap()
        .0
        .is_empty());
    drop(viewer);
    let mut elsewhere = fixture.admin("PROJECT_2").await;
    assert!(elsewhere
        .cloud_upload_list(100, None)
        .await
        .unwrap()
        .0
        .is_empty());
    drop(elsewhere);
    let mut other = fixture
        .scope("OTHER_ORG", "OTHER_PROJECT", "OTHER_ADMIN", false)
        .await
        .unwrap();
    assert!(other
        .cloud_upload_list(100, None)
        .await
        .unwrap()
        .0
        .is_empty());
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn resume_verification_reserves_nothing_and_changes_nothing() {
    let fixture = fixture().await;
    let org = fixture.id("ORG");
    set_quota(org, 1000).await;
    let plan = vec![part(1, 10)];
    let pending = created(
        fixture
            .begin(
                "PROJECT",
                &fresh_key(),
                &fixture.object_key("PROJECT"),
                &plan,
                600,
            )
            .await
            .unwrap(),
    );
    let mut scope = fixture.admin("PROJECT").await;
    // Not yet uploading: nothing to resume.
    assert_eq!(
        code(
            scope
                .cloud_upload_verify_resume(pending.id, pending.revision, &plan)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_CONFLICT".to_owned())
    );
    let claimed = scope.cloud_upload_claim_create(pending.id).await.unwrap();
    let started = scope
        .cloud_upload_started(claimed.id, claimed.revision, "qa-provider-id")
        .await
        .unwrap();
    scope.commit().await.unwrap();

    let mut scope = fixture.admin("PROJECT").await;
    let resumed = scope
        .cloud_upload_verify_resume(started.id, started.revision, &plan)
        .await
        .unwrap();
    assert_eq!(resumed, started);
    let mut other = plan.clone();
    other[0].checksum_sha256 = part(9, 1).checksum_sha256;
    assert_eq!(
        code(
            scope
                .cloud_upload_verify_resume(started.id, started.revision, &other)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_FILE_MISMATCH".to_owned())
    );
    assert_eq!(
        code(
            scope
                .cloud_upload_verify_resume(started.id, started.revision - 1, &plan)
                .await
                .unwrap_err()
        ),
        (409, "CLOUD_UPLOAD_CONFLICT".to_owned())
    );
    scope.commit().await.unwrap();
    // Readers cannot even ask.
    assert!(fixture
        .scope("ORG", "PROJECT", "VIEWER", true)
        .await
        .is_err());

    let mut scope = fixture.admin("PROJECT").await;
    assert_eq!(scope.cloud_upload(started.id).await.unwrap(), started);
    drop(scope);
    assert_eq!(usage(org).await, (10, 0));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn downgrade_refuses_a_nonempty_ledger() {
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    fixture
        .begin(
            "PROJECT",
            &fresh_key(),
            &fixture.object_key("PROJECT"),
            &[part(1, 1)],
            600,
        )
        .await
        .unwrap();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql");
    let set = RevisionSet::load_dir(&dir).unwrap();
    let down = &set.get("0078_cloud_upload_sessions").unwrap().down_sql;
    let mut owner = owner().await;
    let mut tx = owner.begin().await.unwrap();
    let refused = sqlx::raw_sql(down).execute(&mut *tx).await.unwrap_err();
    assert!(refused.to_string().contains("not empty"), "{refused}");
    tx.rollback().await.unwrap();
    let kept: bool = sqlx::query_scalar(
        "SELECT to_regclass('transfers.cloud_upload_sessions') IS NOT NULL
            AND (SELECT relforcerowsecurity FROM pg_catalog.pg_class
                 WHERE oid = 'transfers.cloud_upload_sessions'::regclass)",
    )
    .fetch_one(&mut owner)
    .await
    .unwrap();
    assert!(kept);
}

/// A committed upload ready to publish: the ADMIN's own, with a verified ETag.
async fn committed_upload(fixture: &Fixture, project: &str) -> CloudUpload {
    let upload = created(
        fixture
            .begin(
                project,
                &fresh_key(),
                &fixture.object_key(project),
                &[part(1, 7)],
                600,
            )
            .await
            .unwrap(),
    );
    let mut scope = fixture.admin(project).await;
    let upload = scope
        .cloud_upload_started(upload.id, upload.revision, "up-p")
        .await
        .unwrap();
    let upload = scope
        .cloud_upload_completing(upload.id, upload.revision)
        .await
        .unwrap();
    let upload = scope
        .cloud_upload_committed(upload.id, upload.revision, 7, Some("\"v-1\""))
        .await
        .unwrap();
    scope.commit().await.unwrap();
    upload
}

async fn project_read<'a>(
    fixture: &'a Fixture,
    org: &str,
    project: &str,
    actor: &str,
    edit: bool,
) -> ovg_storage::catalog::ProjectRead<'a> {
    use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
    let policy = if edit {
        ProjectReadPolicy::UnrestrictedEdit
    } else {
        ProjectReadPolicy::Unrestricted
    };
    ProjectRead::begin(
        &fixture.pool,
        fixture.id(org),
        fixture.id(project),
        fixture.id(actor),
        fixture.id(&format!("{actor}_SESSION")),
        policy,
    )
    .await
    .unwrap()
}

fn cloud_raster(
    object: ovg_storage::raster::CommittedObject,
) -> ovg_storage::raster::NewCloudRaster {
    ovg_storage::raster::NewCloudRaster {
        name: "Ortho".into(),
        metadata: serde_json::json!({"method": "rgb", "epsg": 9210, "maxzoom": 0,
            "bounds": [105.0, 20.0, 106.0, 21.0]}),
        tiles: vec![ovg_storage::raster::RasterTile {
            z: 0,
            x: 0,
            y: 0,
            png: vec![1, 2, 3],
        }],
        object,
        actor_id: Uuid::nil(),
        actor_display: "Cloud QA owner".into(),
    }
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn publication_pins_the_verified_object_once_and_stays_in_scope() {
    use ovg_storage::raster;
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    let upload = committed_upload(&fixture, "PROJECT").await;

    // Only the uploader, in the upload's own project, sees the committed object.
    let mut viewer = project_read(&fixture, "ORG", "PROJECT", "VIEWER", false).await;
    assert_eq!(
        raster::committed_cloud_object(&mut viewer, upload.id)
            .await
            .unwrap(),
        None
    );
    drop(viewer);
    let mut elsewhere = project_read(&fixture, "ORG", "PROJECT_2", "ADMIN", true).await;
    assert_eq!(
        raster::committed_cloud_object(&mut elsewhere, upload.id)
            .await
            .unwrap(),
        None
    );
    drop(elsewhere);

    // CHECK rejects incomplete pins even when the comparison would be UNKNOWN.
    // Exercise the actual insert as the scoped runtime before a valid publication.
    for (bytes, etag) in [
        (None, Some("\"v-1\"")),
        (Some(7_i64), None),
        (None, None),
        (Some(0), Some("\"v-1\"")),
        (Some(7), Some("")),
    ] {
        let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
        let err = sqlx::query(
            "INSERT INTO raster.layers
                (organization_id, project_id, id, name, metadata, cog, byte_size,
                 source_upload_id, source_object_bytes, source_object_etag)
             VALUES ($1, $2, $3, 'Malformed pin', '{}'::jsonb, NULL, 3, $4, $5, $6)",
        )
        .bind(fixture.id("ORG"))
        .bind(fixture.id("PROJECT"))
        .bind(Uuid::new_v4())
        .bind(upload.id)
        .bind(bytes)
        .bind(etag)
        .execute(&mut **edit.transaction())
        .await
        .unwrap_err();
        assert!(err.to_string().contains("ck_raster_layer_payload"), "{err}");
        drop(edit);
    }

    let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
    let object = raster::committed_cloud_object(&mut edit, upload.id)
        .await
        .unwrap()
        .expect("own committed upload");
    assert_eq!((object.bytes, object.etag.as_str()), (7, "\"v-1\""));
    let mut input = cloud_raster(object.clone());
    input.actor_id = fixture.id("ADMIN");
    let (layer, created) = raster::insert_cloud_layer(&mut edit, input).await.unwrap();
    assert!(created);
    edit.commit().await.unwrap();

    // A repeat (or a lost response retried) returns the same layer and adds nothing.
    let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
    let mut input = cloud_raster(object.clone());
    input.actor_id = fixture.id("ADMIN");
    let (again, created) = raster::insert_cloud_layer(&mut edit, input).await.unwrap();
    assert!(!created);
    assert_eq!(again["id"], layer["id"]);
    let id: Uuid = layer["id"].as_str().unwrap().parse().unwrap();
    // The layer keeps no COG bytes: bytea readers skip it and the pinned version is returned.
    assert_eq!(raster::file_size(&mut edit, id).await.unwrap(), None);
    assert_eq!(
        raster::cloud_source(&mut edit, id).await.unwrap(),
        Some((object.object_key.clone(), 7, "\"v-1\"".to_owned()))
    );
    edit.commit().await.unwrap();
    let mut owner = owner().await;
    let (tiles, audits): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM raster.tiles WHERE layer_id = $1),
                (SELECT count(*) FROM audit.audit_events
                  WHERE resource_id = $1 AND action = 'raster.layer.publish')",
    )
    .bind(id)
    .fetch_one(&mut owner)
    .await
    .unwrap();
    assert_eq!((tiles, audits), (1, 1));

    // Another tenant can neither see the layer nor attach a layer to this upload.
    let mut other = project_read(&fixture, "OTHER_ORG", "OTHER_PROJECT", "OTHER_ADMIN", true).await;
    assert_eq!(raster::cloud_source(&mut other, id).await.unwrap(), None);
    assert!(raster::insert_cloud_layer(&mut other, cloud_raster(object))
        .await
        .is_err());
    drop(other);

    // A downgrade would orphan the layer's data, so it is refused while the layer exists.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql");
    let set = RevisionSet::load_dir(&dir).unwrap();
    let down = &set.get("0080_raster_cloud_object_source").unwrap().down_sql;
    let mut tx = owner.begin().await.unwrap();
    let refused = sqlx::raw_sql(down).execute(&mut *tx).await.unwrap_err();
    assert!(
        refused.to_string().contains("reference cloud objects"),
        "{refused}"
    );
    tx.rollback().await.unwrap();
    let forced: bool = sqlx::query_scalar(
        "SELECT relforcerowsecurity FROM pg_catalog.pg_class WHERE oid = 'raster.layers'::regclass",
    )
    .fetch_one(&mut owner)
    .await
    .unwrap();
    assert!(forced, "a refused downgrade keeps forced row security");
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the cloud ledger fixture variables"]
async fn derived_archives_pin_once_stay_server_side_and_block_downgrade() {
    use ovg_storage::raster;
    let fixture = fixture().await;
    set_quota(fixture.id("ORG"), 1000).await;
    let upload = committed_upload(&fixture, "PROJECT").await;
    let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
    let object = raster::committed_cloud_object(&mut edit, upload.id)
        .await
        .unwrap()
        .expect("own committed upload");
    let mut input = cloud_raster(object);
    input.actor_id = fixture.id("ADMIN");
    let (layer, created) = raster::insert_cloud_layer(&mut edit, input).await.unwrap();
    assert!(created);
    let id: Uuid = layer["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(raster::derived_pmtiles(&mut edit, id).await.unwrap(), None);
    let unpinned = raster::derived_pmtiles_receipt(&mut edit, id, (40, "\"d-1\""))
        .await
        .unwrap()
        .expect("existing layer without an archive");
    assert!(!unpinned.1);
    assert!(unpinned.0.get("webp").is_none());

    let webp = serde_json::json!({"format": "pmtiles", "minzoom": 0, "maxzoom": 0, "tiles": 1});
    let actor = (fixture.id("ADMIN"), "Cloud QA owner".to_owned());
    let pinned =
        raster::pin_derived_pmtiles(&mut edit, id, (40, "\"d-1\""), webp.clone(), actor.clone())
            .await
            .unwrap()
            .expect("first pin");
    // Clients see what the archive offers and its bytes in the layer size, never its pin.
    assert_eq!(pinned["webp"], webp);
    assert_eq!(
        pinned["byte_size"].as_i64(),
        Some(layer["byte_size"].as_i64().unwrap() + 40)
    );
    assert!(!pinned.to_string().contains("d-1"));
    // The pin is immutable: a second one changes nothing.
    let again =
        raster::pin_derived_pmtiles(&mut edit, id, (41, "\"d-2\""), webp.clone(), actor.clone());
    assert_eq!(again.await.unwrap(), None);
    assert_eq!(
        raster::derived_pmtiles(&mut edit, id).await.unwrap(),
        Some((40, "\"d-1\"".to_owned()))
    );
    edit.commit().await.unwrap();

    // Simulate a lost COMMIT acknowledgement: a new scoped transaction must recover
    // the authoritative layer without pinning it again or exposing the ETag.
    let mut read = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
    let recovered = raster::derived_pmtiles_receipt(&mut read, id, (40, "\"d-1\""))
        .await
        .unwrap()
        .expect("committed archive");
    assert!(recovered.1);
    assert_eq!(recovered.0, pinned);
    assert!(!recovered.0.to_string().contains("d-1"));
    for candidate in [(41, "\"d-1\""), (40, "\"d-2\"")] {
        let receipt = raster::derived_pmtiles_receipt(&mut read, id, candidate)
            .await
            .unwrap()
            .expect("the layer still exists");
        assert!(!receipt.1);
    }
    assert!(
        raster::derived_pmtiles_receipt(&mut read, Uuid::new_v4(), (40, "\"d-1\""))
            .await
            .unwrap()
            .is_none()
    );
    read.commit().await.unwrap();

    // Both pin columns or neither: reject UNKNOWN in either direction.
    for (bytes, etag) in [
        (Some(40_i64), None),
        (None, Some("\"d-1\"")),
        (Some(0), Some("\"d-1\"")),
        (Some(40), Some("")),
    ] {
        let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
        let invalid = sqlx::query(
            "UPDATE raster.layers
             SET derived_pmtiles_bytes = $2, derived_pmtiles_etag = $3 WHERE id = $1",
        )
        .bind(id)
        .bind(bytes)
        .bind(etag)
        .execute(&mut **edit.transaction())
        .await
        .unwrap_err();
        assert!(
            invalid
                .to_string()
                .contains("ck_raster_layer_derived_pmtiles"),
            "{invalid}"
        );
        drop(edit);
    }
    // 0081 grants the runtime UPDATE on the pin, size and metadata columns only.
    let mut edit = project_read(&fixture, "ORG", "PROJECT", "ADMIN", true).await;
    let renamed = sqlx::query("UPDATE raster.layers SET name = 'renamed' WHERE id = $1")
        .bind(id)
        .execute(&mut **edit.transaction())
        .await
        .unwrap_err();
    assert!(
        renamed.to_string().contains("permission denied"),
        "{renamed}"
    );
    drop(edit);

    // Another tenant can neither read nor set it.
    let mut other = project_read(&fixture, "OTHER_ORG", "OTHER_PROJECT", "OTHER_ADMIN", true).await;
    assert_eq!(raster::derived_pmtiles(&mut other, id).await.unwrap(), None);
    assert!(
        raster::derived_pmtiles_receipt(&mut other, id, (40, "\"d-1\""))
            .await
            .unwrap()
            .is_none()
    );
    let foreign = raster::pin_derived_pmtiles(&mut other, id, (1, "x"), webp, actor);
    assert_eq!(foreign.await.unwrap(), None);
    drop(other);

    let mut owner = owner().await;
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events
          WHERE resource_id = $1 AND action = 'raster.layer.derive'",
    )
    .bind(id)
    .fetch_one(&mut owner)
    .await
    .unwrap();
    assert_eq!(audits, 1);

    // A downgrade would leave the archive unreferenced, so it is refused while pinned.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql");
    let set = RevisionSet::load_dir(&dir).unwrap();
    let down = &set.get("0081_raster_derived_pmtiles").unwrap().down_sql;
    let mut tx = owner.begin().await.unwrap();
    let refused = sqlx::raw_sql(down).execute(&mut *tx).await.unwrap_err();
    assert!(
        refused.to_string().contains("derived archives"),
        "{refused}"
    );
    tx.rollback().await.unwrap();
}
