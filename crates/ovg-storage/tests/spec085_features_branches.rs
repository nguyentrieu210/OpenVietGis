//! Real PostGIS qualification of the independent-features rebase profile and
//! the data-branch lifecycle (SPEC 085 §06A/§06B). Each test seeds its own tenant,
//! project, Point layer and two distinct unrestricted editors (common::seed) on a
//! disposable migrated database; never run it on live or shared data.
mod common;

use ovg_storage::editing::{CommitRequest, EditError, EditScope, Guard};
use ovg_storage::tenancy::TenantTx;
use ovg_storage::DbPool;
use serde_json::{json, Value};
use uuid::Uuid;

struct Fixture {
    pool: DbPool,
    org: Uuid,
    project: Uuid,
    source: Uuid,
    actors: [(Uuid, Uuid); 2],
    schema: String,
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
    async fn scope(&self, who: usize) -> EditScope<'_> {
        let (actor, session) = self.actors[who];
        EditScope::begin(
            &self.pool,
            self.org,
            self.project,
            actor,
            session,
            Guard::ScopedAllowed,
        )
        .await
        .unwrap()
    }

    async fn current_content_revision(&self, feature_id: &str) -> String {
        let mut scope = self.scope(0).await;
        let versions = scope
            .feature_versions(self.source, &[feature_id.to_owned()])
            .await
            .unwrap();
        scope.rollback().await.unwrap();
        assert_eq!(versions["schema_revision"], self.schema);
        versions["content_revision"].as_str().unwrap().to_owned()
    }

    /// Run `f` in one transaction for actor `who`, committing only on success.
    async fn run<T>(
        &self,
        who: usize,
        f: impl for<'a, 'b> FnOnce(
            &'a mut EditScope<'b>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<T, EditError>> + Send + 'a>,
        >,
    ) -> Result<T, EditError> {
        let mut scope = self.scope(who).await;
        match f(&mut scope).await {
            Ok(value) => {
                scope.commit().await?;
                Ok(value)
            }
            Err(error) => {
                scope.rollback().await?;
                Err(error)
            }
        }
    }

    async fn commit(
        &self,
        who: usize,
        policy: Option<&'static str>,
        base: &str,
        op: &str,
        operations: Value,
    ) -> Result<Value, EditError> {
        let request: CommitRequest = serde_json::from_value(json!({
            "operation_id": op, "base_content_revision": base,
            "base_schema_revision": self.schema, "summary": "SPEC085 isolated integration",
            "operations": operations
        }))
        .unwrap();
        let source = self.source;
        self.run(who, move |scope| {
            Box::pin(async move {
                match policy {
                    Some("independent-features-v1") => {
                        scope
                            .commit_changeset_rebase_features_v1(source, request)
                            .await
                    }
                    Some(_) => {
                        scope
                            .commit_changeset_rebase_attributes_v1(source, request)
                            .await
                    }
                    None => scope.commit_changeset(source, request).await,
                }
            })
        })
        .await
    }
}

fn point(lon: f64, lat: f64) -> Value {
    json!({"type": "Point", "coordinates": [lon, lat]})
}

fn attrs(code: &str, metric: i64) -> Value {
    json!({"code": code, "ward": "W1", "metric_val": metric, "active": true})
}

fn create(fid: &str, lon: f64, lat: f64) -> Value {
    json!({"op_type": "create", "feature_id": fid, "properties": attrs("base", 1),
           "geometry": point(lon, lat)})
}

async fn fixture() -> Fixture {
    let s = common::seed().await;
    Fixture {
        pool: s.pool,
        org: s.org,
        project: s.project,
        source: s.source,
        actors: [s.a, s.b],
        schema: s.schema,
    }
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn independent_features_profile_rebases_only_provably_independent_edits() {
    let f = fixture().await;
    let prefix = format!("f085-{}", Uuid::new_v4().simple());
    let (far1, far2, near) = (
        format!("{prefix}-1"),
        format!("{prefix}-2"),
        format!("{prefix}-3"),
    );
    let op = |s: &str| format!("{prefix}-{s}");
    let current = f.current_content_revision(&far1).await;
    let seeded = f
        .commit(
            0,
            None,
            &current,
            &op("seed"),
            json!([create(&far1, 105.0, 21.0), create(&far2, 106.0, 22.0)]),
        )
        .await
        .unwrap();
    let base = revision(&seeded);

    // A moves feature 1; B (still on `base`) edits and creates other features.
    let moved = f
        .commit(
            0,
            None,
            &base,
            &op("a-move"),
            json!([{"op_type": "update", "feature_id": far1, "geometry": point(105.0001, 21.0)}]),
        )
        .await
        .unwrap();

    // No field map is a geometry-only update. A supplied map must explicitly
    // include every field, even when the target feature has not changed.
    let moved_revision = revision(&moved);
    for (base, attempt) in [(&moved_revision, "fresh"), (&base, "stale")] {
        let omitted_field = f
            .commit(
                1,
                Some("independent-features-v1"),
                base,
                &op(attempt),
                json!([{"op_type": "update", "feature_id": far2,
                        "properties": {"code": "replacement", "ward": "W1", "active": true}}]),
            )
            .await
            .unwrap_err();
        assert_eq!(code(&omitted_field), "REBASE_COMPLETE_SNAPSHOT_REQUIRED");
    }

    let strict = f
        .commit(
            1,
            None,
            &base,
            &op("b-strict"),
            json!([create(&near, 108.0, 23.0)]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&strict), "STALE_CONTENT_REVISION");
    let rebased = f
        .commit(
            1,
            Some("independent-features-v1"),
            &base,
            &op("b-features"),
            json!([create(&near, 108.0, 23.0),
                   {"op_type": "update", "feature_id": far2, "geometry": point(106.0001, 22.0)}]),
        )
        .await
        .unwrap();
    assert_eq!(rebased["base_content_revision"], revision(&moved));
    assert_eq!(
        rebased["operations"][1]["after_properties"],
        attrs("base", 1)
    );
    // Same operation ID and payload: the original receipt, not a second commit.
    let replay = f
        .commit(
            1,
            Some("independent-features-v1"),
            &base,
            &op("b-features"),
            json!([create(&near, 108.0, 23.0),
                   {"op_type": "update", "feature_id": far2, "geometry": point(106.0001, 22.0)}]),
        )
        .await
        .unwrap();
    assert_eq!(replay, rebased);

    // A geometry edit on a feature A already moved, or one whose area an
    // intervening geometry change intersects, fails closed.
    let current = revision(&rebased);
    let touched = f
        .commit(
            1,
            Some("independent-features-v1"),
            &base,
            &op("b-touched-geometry"),
            json!([{"op_type": "update", "feature_id": far1, "geometry": point(105.5, 21.5)}]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&touched), "FEATURE_REBASE_CONFLICT");
    // Unknown base: history cannot be proven, draft preserved.
    let unknown = f
        .commit(
            1,
            Some("independent-features-v1"),
            &"0".repeat(64),
            &op("b-unknown"),
            json!([create(&format!("{prefix}-4"), 109.0, 24.0)]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&unknown), "REBASE_HISTORY_UNAVAILABLE");
    // Nothing from the refused requests was written.
    f.commit(
        0,
        None,
        &current,
        &op("verify-clean"),
        json!([create(&format!("{prefix}-4"), 109.0, 24.0)]),
    )
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn branch_review_merge_and_authority_rules() {
    let f = fixture().await;
    let prefix = format!("b085-{}", Uuid::new_v4().simple());
    let fid = format!("{prefix}-1");
    let current = f.current_content_revision(&fid).await;
    let seeded = f
        .commit(
            0,
            None,
            &current,
            &format!("{prefix}-seed"),
            json!([create(&fid, 105.0, 21.0)]),
        )
        .await
        .unwrap();
    let base = revision(&seeded);
    let source = f.source;
    let reviewer = f.actors[1].0;

    // Author A opens a reviewed branch, stages a draft and asks B to review.
    let branch = f
        .run(0, move |s| {
            Box::pin(async move { s.create_branch(source, "review me", None, true).await })
        })
        .await
        .unwrap();
    let branch_id: Uuid = branch["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(branch["base_content_revision"], base);
    let draft = json!([{"op_type": "update", "feature_id": fid,
                        "properties": attrs("branch", 7)}]);
    let draft_for_save = draft.clone();
    let saved = f
        .run(0, move |s| {
            Box::pin(async move { s.save_branch(branch_id, 1, &draft_for_save, None).await })
        })
        .await
        .unwrap();
    assert_eq!(saved["draft_revision"], 2);

    // Unapproved: merge is refused and writes nothing.
    let refused = f
        .run(0, move |s| {
            Box::pin(async move { s.merge_branch(branch_id, 2, "merge", None, None).await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&refused), "BRANCH_REVIEW_REQUIRED");

    // The author cannot review their own branch.
    let author = f.actors[0].0;
    let self_review = f
        .run(0, move |s| {
            Box::pin(async move { s.request_branch_review(branch_id, 2, author).await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&self_review), "INVALID_REVIEWER");
    f.run(0, move |s| {
        Box::pin(async move { s.request_branch_review(branch_id, 2, reviewer).await })
    })
    .await
    .unwrap();

    // Only the assigned reviewer decides, and not the author.
    let wrong = f
        .run(0, move |s| {
            Box::pin(async move { s.decide_branch_review(branch_id, "approved", "").await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&wrong), "FORBIDDEN");
    f.run(1, move |s| {
        Box::pin(async move { s.decide_branch_review(branch_id, "approved", "ok").await })
    })
    .await
    .unwrap();

    // Editing the draft after approval clears the approval.
    let draft_again = draft.clone();
    f.run(0, move |s| {
        Box::pin(async move { s.save_branch(branch_id, 2, &draft_again, None).await })
    })
    .await
    .unwrap();
    let cleared = f
        .run(0, move |s| {
            Box::pin(async move { s.merge_branch(branch_id, 3, "merge", None, None).await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&cleared), "BRANCH_REVIEW_REQUIRED");

    // Re-review, then the target advances after approval: a rebase merge needs a
    // new review (approval never covers unseen content); strict is the plain 409.
    f.run(0, move |s| {
        Box::pin(async move { s.request_branch_review(branch_id, 3, reviewer).await })
    })
    .await
    .unwrap();
    f.run(1, move |s| {
        Box::pin(async move { s.decide_branch_review(branch_id, "approved", "ok").await })
    })
    .await
    .unwrap();
    f.commit(
        1,
        None,
        &base,
        &format!("{prefix}-other"),
        json!([create(&format!("{prefix}-2"), 107.0, 22.0)]),
    )
    .await
    .unwrap();
    let stale_review = f
        .run(0, move |s| {
            Box::pin(async move {
                s.merge_branch(branch_id, 3, "merge", Some("independent-features-v1"), None)
                    .await
            })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&stale_review), "BRANCH_REVIEW_STALE");
    let strict = f
        .run(0, move |s| {
            Box::pin(async move { s.merge_branch(branch_id, 3, "merge", None, None).await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&strict), "STALE_CONTENT_REVISION");
}

impl Fixture {
    /// Rows stored under `fid` in the layer's source (duplicates would show as > 1).
    async fn stored(&self, fid: &str) -> i64 {
        let mut scope = self.scope(0).await;
        // Reading the source first binds the project, which the row policy needs.
        scope
            .feature_versions(self.source, &[fid.to_owned()])
            .await
            .unwrap();
        let count = sqlx::query_scalar(
            "SELECT count(*) FROM spatial.reference_features
             WHERE organization_id=$1 AND project_id=$2 AND source_id=$3 AND feature_id=$4",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(self.source)
        .bind(fid)
        .fetch_one(&mut **scope.tx_mut())
        .await
        .unwrap();
        scope.rollback().await.unwrap();
        count
    }

    /// Owner A revokes B's project editor grant (B's only grant; B stays an org member).
    async fn revoke_b(&self) {
        let (actor, session) = self.actors[0];
        let mut tx = TenantTx::begin(&self.pool, actor, session, "SPEC085 A")
            .await
            .unwrap();
        tx.member(self.org, true, false).await.unwrap();
        let grants = tx.list_grants(self.org).await.unwrap();
        let active: Vec<&Value> = grants
            .iter()
            .filter(|g| g["project_id"] == json!(self.project) && g["revoked_at"].is_null())
            .collect();
        assert_eq!(active.len(), 1, "B holds the only project grant");
        let grant: Uuid = active[0]["id"].as_str().unwrap().parse().unwrap();
        tx.revoke_grant(self.org, grant).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// `author` opens a reviewed branch with one attribute edit of `fid`, `reviewer` approves.
    async fn approved_branch(&self, author: usize, reviewer: usize, fid: &str) -> Uuid {
        let source = self.source;
        let branch = self
            .run(author, move |s| {
                Box::pin(async move { s.create_branch(source, "approved", None, true).await })
            })
            .await
            .unwrap();
        let branch: Uuid = branch["id"].as_str().unwrap().parse().unwrap();
        let draft = json!([{"op_type": "update", "feature_id": fid,
                            "properties": attrs("branch", 9)}]);
        self.run(author, move |s| {
            Box::pin(async move { s.save_branch(branch, 1, &draft, None).await })
        })
        .await
        .unwrap();
        let reviewer_id = self.actors[reviewer].0;
        self.run(author, move |s| {
            Box::pin(async move { s.request_branch_review(branch, 2, reviewer_id).await })
        })
        .await
        .unwrap();
        self.run(reviewer, move |s| {
            Box::pin(async move { s.decide_branch_review(branch, "approved", "ok").await })
        })
        .await
        .unwrap();
        branch
    }
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn approved_branch_cannot_merge_after_reviewer_or_merger_loses_access() {
    let f = fixture().await;
    let prefix = format!("v085-{}", Uuid::new_v4().simple());
    let fid = format!("{prefix}-1");
    let current = f.current_content_revision(&fid).await;
    let seeded = f
        .commit(
            0,
            None,
            &current,
            &format!("{prefix}-seed"),
            json!([create(&fid, 105.0, 21.0)]),
        )
        .await
        .unwrap();
    let target = revision(&seeded);
    // A's branch reviewed by B, and B's branch reviewed by A; then B loses the project grant.
    let by_a = f.approved_branch(0, 1, &fid).await;
    let by_b = f.approved_branch(1, 0, &fid).await;
    f.revoke_b().await;

    // The approval of a reviewer who lost review authority no longer counts.
    let refused = f
        .run(0, move |s| {
            Box::pin(async move { s.merge_branch(by_a, 2, "merge", None, None).await })
        })
        .await
        .unwrap_err();
    assert_eq!(code(&refused), "BRANCH_REVIEW_AUTHORITY_CHANGED");

    // A merger without edit access gets no edit scope, or a refused merge.
    let (b, session) = f.actors[1];
    match EditScope::begin(&f.pool, f.org, f.project, b, session, Guard::ScopedAllowed).await {
        Err(_) => {}
        Ok(mut scope) => {
            let merged = scope.merge_branch(by_b, 2, "merge", None, None).await;
            scope.rollback().await.unwrap();
            assert!(merged.is_err(), "a revoked editor merged: {merged:?}");
        }
    }
    // The target did not move.
    assert_eq!(f.current_content_revision(&fid).await, target);
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn concurrent_creates_of_one_feature_id_land_exactly_once() {
    let f = fixture().await;
    let prefix = format!("c085-{}", Uuid::new_v4().simple());
    for (round, policy) in [(0, None), (1, Some("independent-features-v1"))] {
        let fid = format!("{prefix}-{round}");
        let base = f.current_content_revision(&fid).await;
        // Both editors start from the same base and send at the same time.
        let (op_a, op_b) = (format!("{fid}-a"), format!("{fid}-b"));
        let (a, b) = tokio::join!(
            f.commit(0, policy, &base, &op_a, json!([create(&fid, 105.0, 21.0)])),
            f.commit(1, policy, &base, &op_b, json!([create(&fid, 105.5, 21.5)])),
        );
        let (won, lost) = match (a, b) {
            (Ok(won), Err(lost)) | (Err(lost), Ok(won)) => (won, lost),
            other => panic!("{policy:?}: exactly one create must land: {other:?}"),
        };
        assert!(
            matches!(
                code(&lost),
                "STALE_CONTENT_REVISION" | "FEATURE_REBASE_CONFLICT" | "FEATURE_EXISTS"
            ),
            "{policy:?}: {lost:?}"
        );
        assert_eq!(f.stored(&fid).await, 1, "{policy:?}: no duplicate");
        assert_eq!(f.current_content_revision(&fid).await, revision(&won));
    }
}
