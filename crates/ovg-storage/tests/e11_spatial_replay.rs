use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
use ovg_storage::e11_outbox::{SpatialCursor, SpatialReplay};
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

fn fixture(key: &str) -> Uuid {
    std::env::var(key).unwrap().parse().unwrap()
}

#[tokio::test]
#[ignore = "requires isolated migrated PostGIS fixture; executed by E11 CI"]
async fn postgres_replay_is_bounded_and_authorized() {
    let pool = DbPool::connect(
        &std::env::var("E11_RUNTIME_URL").unwrap(),
        DbPoolConfig::default(),
    )
    .await
    .unwrap();
    let org = fixture("E11_ORG");
    let project = fixture("E11_PROJECT");
    let user = fixture("E11_USER");
    let session = fixture("E11_SESSION");
    let mut read = ProjectRead::begin(
        &pool,
        org,
        project,
        user,
        session,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .unwrap();

    let cursor = match read.replay_spatial_invalidations(None, 1).await.unwrap() {
        SpatialReplay::SnapshotRequired {
            latest_cursor: Some(cursor),
        } => cursor,
        other => panic!("expected retention fallback, got {other:?}"),
    };
    let start = SpatialCursor {
        epoch: cursor.epoch,
        sequence: cursor.sequence - 2,
    };
    match read
        .replay_spatial_invalidations(Some(start), 1)
        .await
        .unwrap()
    {
        SpatialReplay::Events {
            events,
            next_cursor: Some(next),
            has_more,
        } => {
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].sequence, start.sequence + 1);
            assert_eq!(events[0].kind, "spatial_change");
            assert_eq!(next.sequence, start.sequence + 1);
            assert!(has_more);
        }
        other => panic!("expected page, got {other:?}"),
    }
    assert!(matches!(
        read.replay_spatial_invalidations(
            Some(SpatialCursor {
                epoch: Uuid::new_v4(),
                sequence: 1,
            }),
            10,
        )
        .await
        .unwrap(),
        SpatialReplay::SnapshotRequired { .. }
    ));
    assert!(read.replay_spatial_invalidations(None, 501).await.is_err());
    read.commit().await.unwrap();

    assert!(ProjectRead::begin(
        &pool,
        fixture("E11_OTHER_ORG"),
        fixture("E11_OTHER_PROJECT"),
        user,
        session,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .is_err());
}

/// Self-seeding qualification: needs only a disposable migrated database with the candidate
/// `infra/rust-platform/e11/outbox.sql` applied (E11_RUNTIME_URL, E11_ISOLATED=1).
mod seeded {
    use ovg_core::AppError;
    use ovg_storage::catalog::{ManualFieldInput, ProjectRead, ProjectReadPolicy};
    use ovg_storage::e11_outbox::{SpatialCursor, SpatialReplay};
    use ovg_storage::editing::{CommitRequest, EditScope, Guard};
    use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
    use ovg_storage::tenancy::TenantTx;
    use ovg_storage::{DbPool, DbPoolConfig};
    use serde_json::json;
    use uuid::Uuid;

    struct Tenant {
        user: Uuid,
        session: Uuid,
        org: Uuid,
        project: Uuid,
        source: Uuid,
    }

    async fn pool() -> DbPool {
        assert_eq!(
            std::env::var("E11_ISOLATED").as_deref(),
            Ok("1"),
            "never run against production data"
        );
        DbPool::connect(
            &std::env::var("E11_RUNTIME_URL").unwrap(),
            DbPoolConfig::default(),
        )
        .await
        .unwrap()
    }

    /// A fresh human, organization, project and Point layer.
    async fn tenant(pool: &DbPool, name: &str) -> Tenant {
        let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
        let claims = ExternalIdentityClaims {
            issuer: format!("https://idm.e11.test/{tag}"),
            subject: name.into(),
            display_name: format!("E11 {name}"),
            email: None,
            email_verified: false,
        };
        let Ok(login) = complete_oidc_login(pool, &claims, 3600, true).await else {
            panic!("login failed");
        };
        let (user, session) = (login.user_id, login.session_id);
        let mut tx = TenantTx::begin(pool, user, session, "E11").await.unwrap();
        let (org, _) = tx
            .create_organization("E11 replay", &format!("e11-{tag}"))
            .await
            .unwrap();
        let project = tx
            .create_project(org.id, None, "Replay", &format!("replay-{tag}"))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let mut read = ProjectRead::begin_edit(pool, org.id, project.id, user, session)
            .await
            .unwrap();
        let fields = [ManualFieldInput {
            field_id: "code".into(),
            name: "code".into(),
            field_type: "text".into(),
            nullable: true,
        }];
        let created = read
            .create_manual_layer(Uuid::new_v4(), "Points", "Point", &fields, "E11")
            .await
            .unwrap();
        read.commit().await.unwrap();
        Tenant {
            user,
            session,
            org: org.id,
            project: project.id,
            source: created["source_id"].as_str().unwrap().parse().unwrap(),
        }
    }

    /// One committed changeset creating one point; the outbox trigger records it.
    async fn edit(pool: &DbPool, t: &Tenant, n: usize) {
        let mut scope = EditScope::begin(
            pool,
            t.org,
            t.project,
            t.user,
            t.session,
            Guard::ScopedAllowed,
        )
        .await
        .unwrap();
        let fid = format!("e11-{}-{n}", t.project.simple());
        let versions = scope
            .feature_versions(t.source, std::slice::from_ref(&fid))
            .await
            .unwrap();
        let request: CommitRequest = serde_json::from_value(json!({
            "operation_id": format!("e11-{}-{n}", Uuid::new_v4().simple()),
            "base_content_revision": versions["content_revision"],
            "base_schema_revision": versions["schema_revision"],
            "summary": "E11 replay qualification",
            "operations": [{"op_type": "create", "feature_id": fid, "properties": {"code": n.to_string()},
                "geometry": {"type": "Point", "coordinates": [105.84 + n as f64 * 0.001, 21.02]}}]
        }))
        .unwrap();
        scope.commit_changeset(t.source, request).await.unwrap();
        scope.commit().await.unwrap();
    }

    async fn read<'a>(pool: &'a DbPool, t: &Tenant) -> ProjectRead<'a> {
        ProjectRead::begin(
            pool,
            t.org,
            t.project,
            t.user,
            t.session,
            ProjectReadPolicy::Unrestricted,
        )
        .await
        .unwrap()
    }

    fn page(replay: SpatialReplay) -> (Vec<i64>, Option<SpatialCursor>, bool) {
        match replay {
            SpatialReplay::Events {
                events,
                next_cursor,
                has_more,
            } => {
                assert!(events.iter().all(|e| e.kind == "spatial_change"));
                (
                    events.iter().map(|e| e.sequence).collect(),
                    next_cursor,
                    has_more,
                )
            }
            other => panic!("expected an event page, got {other:?}"),
        }
    }

    #[tokio::test]
    #[ignore = "requires a disposable migrated PostGIS database with the E11 candidate outbox applied"]
    async fn seeded_replay_is_bounded_ordered_and_tenant_scoped() {
        let pool = pool().await;
        let a = tenant(&pool, "owner-a").await;
        let b = tenant(&pool, "owner-b").await;
        for n in 0..3 {
            edit(&pool, &a, n).await;
        }
        let mut r = read(&pool, &a).await;
        // Whole stream from the start: contiguous 1..=watermark, no more.
        let (all, end, more) = page(r.replay_spatial_invalidations(None, 500).await.unwrap());
        let watermark = end.unwrap();
        assert!(all.len() >= 3 && !more);
        assert_eq!(all, (1..=watermark.sequence).collect::<Vec<_>>());
        // One-row pages resume exactly after the cursor.
        let start = SpatialCursor {
            epoch: watermark.epoch,
            sequence: watermark.sequence - 2,
        };
        let (one, next, more) = page(
            r.replay_spatial_invalidations(Some(start), 1)
                .await
                .unwrap(),
        );
        assert_eq!(
            (one, next.unwrap().sequence, more),
            (vec![start.sequence + 1], start.sequence + 1, true)
        );
        let (rest, next, more) = page(r.replay_spatial_invalidations(next, 1).await.unwrap());
        assert_eq!(
            (rest, next.unwrap(), more),
            (vec![watermark.sequence], watermark, false)
        );
        // Caught up: empty page at the watermark.
        let (none, next, more) = page(
            r.replay_spatial_invalidations(Some(watermark), 10)
                .await
                .unwrap(),
        );
        assert!(none.is_empty() && next == Some(watermark) && !more);
        // A foreign epoch or a cursor past the watermark is never trusted.
        for bad in [
            SpatialCursor {
                epoch: Uuid::new_v4(),
                sequence: 1,
            },
            SpatialCursor {
                epoch: watermark.epoch,
                sequence: watermark.sequence + 1,
            },
        ] {
            assert!(matches!(
                r.replay_spatial_invalidations(Some(bad), 10).await.unwrap(),
                SpatialReplay::SnapshotRequired { latest_cursor: Some(c) } if c == watermark
            ));
        }
        assert!(r.replay_spatial_invalidations(None, 0).await.is_err());
        assert!(r.replay_spatial_invalidations(None, 501).await.is_err());
        r.commit().await.unwrap();

        // Tenant B sees only its own (empty) stream, and A cannot open B's project.
        let mut rb = read(&pool, &b).await;
        let (events, cursor, _) = page(rb.replay_spatial_invalidations(None, 500).await.unwrap());
        assert!(events.is_empty() && cursor.is_none());
        rb.commit().await.unwrap();
        assert!(ProjectRead::begin(
            &pool,
            b.org,
            b.project,
            a.user,
            a.session,
            ProjectReadPolicy::Unrestricted
        )
        .await
        .is_err());
        println!(
            "E11 replay PASS: watermark {} events, tenant scoped",
            watermark.sequence
        );
    }

    /// Run after `infra/rust-platform/e11/rollback.sql`: replay fails closed, editing continues.
    #[tokio::test]
    #[ignore = "requires the disposable database after the E11 candidate rollback"]
    async fn seeded_replay_unavailable_after_rollback() {
        let pool = pool().await;
        let t = tenant(&pool, "after-rollback").await;
        edit(&pool, &t, 0).await;
        let mut r = read(&pool, &t).await;
        match r.replay_spatial_invalidations(None, 10).await {
            Err(AppError::ServiceUnavailable { code, .. }) => {
                assert_eq!(code, "OUTBOX_UNAVAILABLE")
            }
            other => panic!("expected OUTBOX_UNAVAILABLE, got {other:?}"),
        }
        println!("E11 rollback PASS: replay unavailable, commits unaffected");
    }
}
