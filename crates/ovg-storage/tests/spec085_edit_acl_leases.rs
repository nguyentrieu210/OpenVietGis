//! SPEC 085 §06/§07A qualification of per-feature CAS, lease tokens, feature-set leases and the
//! scoped-member ACL matrix against real PostGIS.
//!
//! Always ignored: needs a disposable database migrated through 0071 and OVG085_TEST_ISOLATED=1
//! (it creates features, rules and leases). Run with `--test-threads=1`: the tests share one
//! scoped member, and each revokes its own rules before it ends.
//! Variables (all OVG085_TEST_*):
//! - RUNTIME_URL, ORG, PROJECT.
//! - SOURCE: a ready, editable Polygon source in EPSG:4326 whose only field is `nm` (text,
//!   nullable); LAYER: the layer over SOURCE.
//! - ADMIN, ADMIN_SESSION: an unrestricted human with edit, project.manage and grant management.
//! - OTHER, OTHER_SESSION: a second, distinct unrestricted human editor.
//! - SCOPED, SCOPED_SESSION: an active plain member (not owner/admin) holding a project editor
//!   grant and no GIS rule yet; the tests restrict it by creating rules.
//!
//! Python references and their Rust counterparts:
//! - apps/api/tests/integration/spatial/test_gis_access.py (single scenario): region-bound
//!   update denied/allowed -> acl_update_is_checked_before_and_after; attribute-filter update
//!   denied -> acl_overlapping_grants_union_per_action; rule revoke empties the view ->
//!   acl_revoke_takes_effect_immediately.
//! - tests/spec065/edit_processing.py (two-editor conflict, replay, atomic rollback): not ACL;
//!   its replay and rollback cases are covered by spec085_attribute_rebase.rs and
//!   spec085_features_branches.rs.
use ovg_storage::editing::{CommitRequest, EditError, EditScope, Guard};
use ovg_storage::gis_access::{create_rule, revoke_rule, RuleInput};
use ovg_storage::tenancy::{TenantTx, AUTHORIZATION_MANAGE_GRANTS, PROJECT_MANAGE};
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::{json, Value};
use uuid::Uuid;

fn env(name: &str) -> String {
    assert_eq!(
        std::env::var("OVG085_TEST_ISOLATED").as_deref(),
        Ok("1"),
        "never run against production data"
    );
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

fn id(name: &str) -> Uuid {
    env(name).parse().unwrap()
}

#[derive(Clone, Copy)]
struct Who {
    actor: Uuid,
    session: Uuid,
}

struct Fixture {
    pool: DbPool,
    org: Uuid,
    project: Uuid,
    source: Uuid,
    layer: Uuid,
    admin: Who,
    other: Who,
    scoped: Who,
}

async fn fixture() -> Fixture {
    let who = |name: &str, session: &str| Who {
        actor: id(name),
        session: id(session),
    };
    let f = Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
            .await
            .unwrap(),
        org: id("ORG"),
        project: id("PROJECT"),
        source: id("SOURCE"),
        layer: id("LAYER"),
        admin: who("ADMIN", "ADMIN_SESSION"),
        other: who("OTHER", "OTHER_SESSION"),
        scoped: who("SCOPED", "SCOPED_SESSION"),
    };
    assert_ne!(
        f.admin.actor, f.other.actor,
        "two distinct unrestricted editors are required"
    );
    f
}

fn code(error: &EditError) -> &str {
    match error {
        EditError::Platform { code, .. } => code,
        other => panic!("unexpected error class: {other:?}"),
    }
}

fn uniq(prefix: &str) -> String {
    format!("{prefix}-{}", &Uuid::new_v4().simple().to_string()[..12])
}

/// Square polygon (lon/lat) with its lower-left corner at (x, y).
fn square(x: f64, y: f64, size: f64) -> Value {
    json!({"type": "Polygon", "coordinates": [[
        [x, y], [x + size, y], [x + size, y + size], [x, y + size], [x, y]]]})
}

fn create_op(feature: &str, geometry: Value) -> Value {
    json!({"op_type": "create", "feature_id": feature, "geometry": geometry,
           "properties": {"nm": feature}})
}

fn region(x: f64, y: f64, w: f64, h: f64) -> Value {
    json!({"type": "Polygon", "coordinates": [[
        [x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]]]})
}

impl Fixture {
    async fn scope(&self, who: Who) -> EditScope<'_> {
        EditScope::begin(
            &self.pool,
            self.org,
            self.project,
            who.actor,
            who.session,
            Guard::ScopedAllowed,
        )
        .await
        .unwrap()
    }

    async fn admin_tx(&self) -> TenantTx {
        let mut tx = TenantTx::begin(&self.pool, self.admin.actor, self.admin.session, "admin")
            .await
            .unwrap();
        tx.member(self.org, true, false).await.unwrap();
        tx.require(self.org, None, None, AUTHORIZATION_MANAGE_GRANTS)
            .await
            .unwrap();
        tx.require(self.org, None, Some(self.project), PROJECT_MANAGE)
            .await
            .unwrap();
        tx.bind_admin_project(self.org, self.project, true)
            .await
            .unwrap();
        tx
    }

    /// Current (content, schema) revision of the source.
    async fn revisions(&self) -> (String, String) {
        let mut tx = self.admin_tx().await;
        sqlx::query_as(
            "SELECT content_revision, schema_revision FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(self.source)
        .fetch_one(&mut **tx.tx_mut())
        .await
        .unwrap()
    }

    /// One changeset by `who` against the current revisions; `extra` adds request fields
    /// such as lease_token. Rolls back on error.
    async fn commit(
        &self,
        who: Who,
        operations: Vec<Value>,
        extra: Value,
    ) -> Result<Value, EditError> {
        let (content, schema) = self.revisions().await;
        let mut body = json!({
            "operation_id": Uuid::new_v4().to_string(), "base_content_revision": content,
            "base_schema_revision": schema, "summary": "SPEC085 isolated integration",
            "operations": operations,
        });
        for (key, value) in extra.as_object().cloned().unwrap_or_default() {
            body[key] = value;
        }
        let request: CommitRequest = serde_json::from_value(body).unwrap();
        let mut scope = self.scope(who).await;
        match scope.commit_changeset(self.source, request).await {
            Ok(value) => {
                scope.commit().await.unwrap();
                Ok(value)
            }
            Err(error) => {
                scope.rollback().await.unwrap();
                Err(error)
            }
        }
    }

    async fn seed(&self, operations: Vec<Value>) {
        self.commit(self.admin, operations, json!({}))
            .await
            .unwrap();
    }

    /// Journal tokens (the last changeset that touched each feature) by feature ID.
    async fn token(&self, feature: &str) -> Value {
        let mut scope = self.scope(self.admin).await;
        let versions = scope
            .feature_versions(self.source, &[feature.to_owned()])
            .await
            .unwrap();
        scope.commit().await.unwrap();
        versions["items"][0]["feature_revision"].clone()
    }

    async fn rule(&self, actions: &[&str], region: Option<Value>, filter: Option<Value>) -> Uuid {
        let mut tx = self.admin_tx().await;
        let rule = RuleInput {
            user_id: Some(self.scoped.actor),
            group_id: None,
            layer_id: self.layer,
            actions: actions.iter().map(|a| (*a).to_owned()).collect(),
            feature_ids: None,
            attribute_filter: filter,
            region,
        };
        let rule = create_rule(
            &mut tx,
            self.org,
            self.project,
            self.admin.actor,
            "admin",
            &rule,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        rule
    }

    async fn revoke(&self, rule: Uuid) {
        let mut tx = self.admin_tx().await;
        revoke_rule(
            &mut tx,
            self.org,
            self.project,
            self.admin.actor,
            "admin",
            rule,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    async fn as_scoped(&self, operations: Vec<Value>) -> Result<Value, EditError> {
        self.commit(self.scoped, operations, json!({})).await
    }
}

fn update_geometry(feature: &str, geometry: Value) -> Value {
    json!({"op_type": "update", "feature_id": feature, "geometry": geometry})
}

fn update_name(feature: &str, name: &str) -> Value {
    json!({"op_type": "update", "feature_id": feature, "properties": {"nm": name}})
}

fn delete_op(feature: &str) -> Value {
    json!({"op_type": "delete", "feature_id": feature})
}

// ---- per-feature CAS -------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn cas_absent_null_token_and_recreate() {
    let f = fixture().await;
    let feature = uniq("cas");
    f.seed(vec![create_op(&feature, square(120.0, 10.0, 0.1))])
        .await;
    let created = f.token(&feature).await;
    assert!(created.is_string(), "a created feature has a journal token");

    // Absent: no precondition, the update goes through.
    f.commit(f.admin, vec![update_name(&feature, "absent")], json!({}))
        .await
        .unwrap();
    let after_absent = f.token(&feature).await;
    assert_ne!(after_absent, created);

    // null = "no journaled change yet": false for a feature that has one.
    let mut op = update_name(&feature, "null");
    op["expected_feature_revision"] = Value::Null;
    let error = f.commit(f.admin, vec![op], json!({})).await.unwrap_err();
    assert_eq!(code(&error), "FEATURE_REVISION_CONFLICT");

    // A stale token conflicts and names the current one; the current token passes.
    let mut stale = update_name(&feature, "stale");
    stale["expected_feature_revision"] = created.clone();
    let error = f.commit(f.admin, vec![stale], json!({})).await.unwrap_err();
    assert_eq!(code(&error), "FEATURE_REVISION_CONFLICT");
    match &error {
        EditError::Platform {
            details: Some(d), ..
        } => {
            assert_eq!(d["current_feature_revision"], after_absent);
            assert_eq!(d["expected_feature_revision"], created);
        }
        other => panic!("details expected: {other:?}"),
    }
    let mut current = update_name(&feature, "current");
    current["expected_feature_revision"] = after_absent.clone();
    f.commit(f.admin, vec![current], json!({})).await.unwrap();
    let before_delete = f.token(&feature).await;

    // Delete and recreate under the same ID: the token moves on both steps, so a token read
    // before the delete cannot be replayed against the recreated feature.
    f.commit(f.admin, vec![delete_op(&feature)], json!({}))
        .await
        .unwrap();
    f.commit(
        f.admin,
        vec![create_op(&feature, square(120.0, 10.0, 0.1))],
        json!({}),
    )
    .await
    .unwrap();
    let recreated = f.token(&feature).await;
    assert_ne!(recreated, before_delete);
    let mut old = update_name(&feature, "replayed");
    old["expected_feature_revision"] = before_delete;
    let error = f.commit(f.admin, vec![old], json!({})).await.unwrap_err();
    assert_eq!(code(&error), "FEATURE_REVISION_CONFLICT");
    let mut fresh = update_name(&feature, "fresh");
    fresh["expected_feature_revision"] = recreated;
    f.commit(f.admin, vec![fresh], json!({})).await.unwrap();
    // The baseline-null case (a feature never touched by a changeset) needs an imported feature
    // and is covered by the Python reference for feature versions.
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn scoped_member_cannot_send_cas_or_lease_tokens() {
    let f = fixture().await;
    let feature = uniq("scoped-cas");
    f.seed(vec![create_op(&feature, square(121.0, 10.0, 0.1))])
        .await;
    let rule = f
        .rule(
            &["read", "create", "geometry", "attributes", "delete"],
            Some(region(120.0, 9.0, 3.0, 3.0)),
            None,
        )
        .await;

    // Without a precondition the same edit is allowed, so the refusal is the precondition's.
    f.as_scoped(vec![update_name(&feature, "plain")])
        .await
        .unwrap();

    let mut cas = update_name(&feature, "cas");
    cas["expected_feature_revision"] = f.token(&feature).await;
    let error = f.as_scoped(vec![cas]).await.unwrap_err();
    assert_eq!(
        code(&error),
        "GIS_SCOPE_DENIED",
        "a revision token can reveal out-of-scope changes"
    );

    let error = f
        .commit(
            f.scoped,
            vec![update_name(&feature, "lease")],
            json!({"lease_token": Uuid::new_v4()}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_SCOPE_DENIED");

    f.revoke(rule).await;
}

// ---- lease token and feature-set leases ------------------------------------------------

async fn acquire(
    f: &Fixture,
    who: Who,
    features: &[String],
    token: Uuid,
) -> Result<Value, EditError> {
    let mut scope = f.scope(who).await;
    match scope
        .acquire_edit_lease_set(f.source, features, token)
        .await
    {
        Ok(value) => {
            scope.commit().await.unwrap();
            Ok(value)
        }
        Err(error) => {
            scope.rollback().await.unwrap();
            Err(error)
        }
    }
}

async fn release(f: &Fixture, who: Who, features: &[String], token: Uuid) {
    let mut scope = f.scope(who).await;
    scope
        .release_edit_lease_set(f.source, features, token)
        .await
        .unwrap();
    scope.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn lease_token_fences_a_second_device_of_the_same_account() {
    let f = fixture().await;
    let (a, b) = (uniq("fence-a"), uniq("fence-b"));
    f.seed(vec![
        create_op(&a, square(122.0, 10.0, 0.1)),
        create_op(&b, square(122.2, 10.0, 0.1)),
    ])
    .await;
    let (device_1, device_2) = (Uuid::new_v4(), Uuid::new_v4());
    acquire(&f, f.admin, &[a.clone(), b.clone()], device_1)
        .await
        .unwrap();

    // Another account is fenced by the lease whatever it sends.
    let error = f
        .commit(f.other, vec![update_name(&a, "other")], json!({}))
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");

    // The same account on a second device, naming its own token, is fenced too.
    let error = f
        .commit(
            f.admin,
            vec![update_name(&a, "second device")],
            json!({"lease_token": device_2}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");

    // Every edited feature must be under the token: one unleased feature fails the changeset.
    let third = uniq("fence-c");
    f.seed(vec![create_op(&third, square(122.4, 10.0, 0.1))])
        .await;
    let error = f
        .commit(
            f.admin,
            vec![update_name(&a, "mixed"), update_name(&third, "mixed")],
            json!({"lease_token": device_1}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");

    // The holder device succeeds, and a create needs no lease.
    f.commit(
        f.admin,
        vec![
            update_name(&a, "holder"),
            update_name(&b, "holder"),
            create_op(&uniq("fence-new"), square(122.6, 10.0, 0.1)),
        ],
        json!({"lease_token": device_1}),
    )
    .await
    .unwrap();

    // After release the token no longer vouches for anything; legacy requests still work.
    release(&f, f.admin, &[a.clone(), b.clone()], device_1).await;
    let error = f
        .commit(
            f.admin,
            vec![update_name(&a, "released")],
            json!({"lease_token": device_1}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");
    f.commit(f.admin, vec![update_name(&a, "legacy")], json!({}))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database (seeds 600 features)"]
async fn feature_set_lease_conflict_cap_and_release() {
    let f = fixture().await;
    let prefix = uniq("set");
    let ids: Vec<String> = (0..600).map(|i| format!("{prefix}-{i:03}")).collect();
    let ops: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(i, fid)| {
            create_op(
                fid,
                square(
                    130.0 + (i % 50) as f64 * 0.01,
                    12.0 + (i / 50) as f64 * 0.01,
                    0.005,
                ),
            )
        })
        .collect();
    f.seed(ops).await;

    // Conflict: all or nothing, and the conflicting IDs are listed.
    let token = Uuid::new_v4();
    acquire(&f, f.admin, &ids[0..2].to_vec(), token)
        .await
        .unwrap();
    let error = acquire(&f, f.other, &ids[1..3].to_vec(), Uuid::new_v4())
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");
    match &error {
        EditError::Platform {
            details: Some(d), ..
        } => {
            assert_eq!(d["feature_ids"], json!([ids[1]]));
        }
        other => panic!("details expected: {other:?}"),
    }
    // Nothing was taken for the non-conflicting ID: another account can still lease it.
    let free = Uuid::new_v4();
    acquire(&f, f.other, &ids[2..3].to_vec(), free)
        .await
        .unwrap();
    release(&f, f.other, &ids[2..3].to_vec(), free).await;
    // The same account under a different token conflicts as well.
    let error = acquire(&f, f.admin, &ids[0..1].to_vec(), Uuid::new_v4())
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FEATURE_LOCKED");
    // Renewing under the same token is fine.
    acquire(&f, f.admin, &ids[0..2].to_vec(), token)
        .await
        .unwrap();

    // Cap: 500 live leases per member (the two above count); a request past it is 429.
    acquire(&f, f.admin, &ids[2..102].to_vec(), token)
        .await
        .unwrap();
    acquire(&f, f.admin, &ids[102..202].to_vec(), token)
        .await
        .unwrap();
    acquire(&f, f.admin, &ids[202..302].to_vec(), token)
        .await
        .unwrap();
    acquire(&f, f.admin, &ids[302..402].to_vec(), token)
        .await
        .unwrap();
    acquire(&f, f.admin, &ids[402..500].to_vec(), token)
        .await
        .unwrap();
    let error = acquire(&f, f.admin, &ids[500..501].to_vec(), token)
        .await
        .unwrap_err();
    assert_eq!(code(&error), "LEASE_LIMIT_EXCEEDED");
    // Another member is not affected by this member's count.
    acquire(&f, f.other, &ids[500..501].to_vec(), Uuid::new_v4())
        .await
        .unwrap();

    // Release frees both the features and the budget.
    for chunk in ids[0..500].chunks(100) {
        release(&f, f.admin, &chunk.to_vec(), token).await;
    }
    acquire(&f, f.admin, &ids[501..502].to_vec(), token)
        .await
        .unwrap();
    release(&f, f.admin, &ids[501..502].to_vec(), token).await;
}

// ---- section 07A scoped ACL matrix -----------------------------------------------------

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_update_is_checked_before_and_after() {
    let f = fixture().await;
    let (inside, outside) = (uniq("upd-in"), uniq("upd-out"));
    f.seed(vec![
        create_op(&inside, square(140.2, 10.2, 0.1)),
        create_op(&outside, square(145.0, 10.2, 0.1)),
    ])
    .await;
    let rule = f
        .rule(
            &["read", "geometry", "attributes"],
            Some(region(140.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;

    // Inside to inside: allowed (before and after are both covered).
    f.as_scoped(vec![update_geometry(&inside, square(140.5, 10.5, 0.1))])
        .await
        .unwrap();
    // Inside to outside: the AFTER state is not covered.
    let error = f
        .as_scoped(vec![update_geometry(&inside, square(145.0, 10.5, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // Outside to inside: the BEFORE state is not covered (and it is not even readable).
    let error = f
        .as_scoped(vec![update_geometry(&outside, square(140.5, 10.5, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // An attribute-only change on an uncovered feature is refused as well.
    let error = f
        .as_scoped(vec![update_name(&outside, "x")])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // A feature that does not exist is indistinguishable from an uncovered one.
    let error = f
        .as_scoped(vec![update_name("no-such-feature", "x")])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    f.revoke(rule).await;
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_delete_needs_the_delete_action_on_the_before_state() {
    let f = fixture().await;
    let (inside, outside) = (uniq("del-in"), uniq("del-out"));
    f.seed(vec![
        create_op(&inside, square(150.2, 10.2, 0.1)),
        create_op(&outside, square(155.0, 10.2, 0.1)),
    ])
    .await;
    let zone = Some(region(150.0, 10.0, 1.0, 1.0));
    let read_only = f
        .rule(&["read", "geometry", "attributes"], zone.clone(), None)
        .await;
    let error = f.as_scoped(vec![delete_op(&inside)]).await.unwrap_err();
    assert_eq!(
        code(&error),
        "GIS_ACCESS_DENIED",
        "covered but no delete action"
    );
    let may_delete = f.rule(&["read", "delete"], zone, None).await;
    let error = f.as_scoped(vec![delete_op(&outside)]).await.unwrap_err();
    assert_eq!(
        code(&error),
        "GIS_ACCESS_DENIED",
        "delete action but the feature is outside"
    );
    f.as_scoped(vec![delete_op(&inside)]).await.unwrap();
    f.revoke(read_only).await;
    f.revoke(may_delete).await;
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_create_is_checked_on_the_after_state() {
    let f = fixture().await;
    let zone = Some(region(160.0, 10.0, 1.0, 1.0));
    let read_only = f
        .rule(&["read", "geometry", "attributes"], zone.clone(), None)
        .await;
    let error = f
        .as_scoped(vec![create_op(&uniq("c1"), square(160.2, 10.2, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED", "no create action");
    let may_create = f.rule(&["read", "create"], zone, None).await;
    f.as_scoped(vec![create_op(&uniq("c2"), square(160.2, 10.2, 0.1))])
        .await
        .unwrap();
    let error = f
        .as_scoped(vec![create_op(&uniq("c3"), square(165.0, 10.2, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(
        code(&error),
        "GIS_ACCESS_DENIED",
        "create action but the new feature is outside"
    );
    // One denied operation rolls the whole changeset back.
    let kept = uniq("c4");
    let error = f
        .as_scoped(vec![
            create_op(&kept, square(160.4, 10.4, 0.1)),
            create_op(&uniq("c5"), square(165.0, 10.4, 0.1)),
        ])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    assert!(
        f.token(&kept).await.is_null(),
        "the permitted create was not applied either"
    );
    f.revoke(read_only).await;
    f.revoke(may_create).await;
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_a_geometry_crossing_the_region_border_is_not_covered() {
    let f = fixture().await;
    let feature = uniq("cross");
    f.seed(vec![create_op(&feature, square(170.2, 10.2, 0.1))])
        .await;
    let rule = f
        .rule(
            &["read", "create", "geometry"],
            Some(region(170.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;
    // Touching the border from the inside is covered (ST_CoveredBy, not ST_Within).
    f.as_scoped(vec![update_geometry(&feature, square(170.0, 10.0, 0.5))])
        .await
        .unwrap();
    // Crossing the border by even a little is not.
    let error = f
        .as_scoped(vec![update_geometry(&feature, square(170.8, 10.5, 0.4))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    let error = f
        .as_scoped(vec![create_op(
            &uniq("cross-new"),
            square(170.8, 10.5, 0.4),
        )])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // A feature whose whole shape fits is allowed to be created.
    f.as_scoped(vec![create_op(&uniq("fit"), square(170.5, 10.5, 0.5))])
        .await
        .unwrap();
    f.revoke(rule).await;
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_overlapping_grants_union_per_action() {
    let f = fixture().await;
    let feature = uniq("union");
    f.seed(vec![create_op(&feature, square(100.0, 10.2, 0.1))])
        .await;
    // Two adjacent zones: each snapshot must be covered by SOME rule that grants the action.
    let west = f
        .rule(
            &["read", "geometry"],
            Some(region(99.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;
    let east = f
        .rule(
            &["read", "geometry"],
            Some(region(100.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;
    // The feature starts at x=100.0..100.1, covered only by the east zone. Moving it into the
    // west zone and back needs one covering rule per snapshot (before and after).
    f.as_scoped(vec![update_geometry(&feature, square(99.5, 10.2, 0.1))])
        .await
        .unwrap();
    f.as_scoped(vec![update_geometry(&feature, square(100.5, 10.2, 0.1))])
        .await
        .unwrap();
    // Geometry grants say nothing about attributes: that action has no covering rule yet.
    let error = f
        .as_scoped(vec![update_name(&feature, "renamed")])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // An attribute rule filtered on the current name matches the BEFORE snapshot but not the
    // renamed AFTER snapshot, so it alone cannot authorize a rename.
    let filtered = f
        .rule(
            &["read", "attributes"],
            Some(region(100.0, 10.0, 1.0, 1.0)),
            Some(json!({"nm": feature})),
        )
        .await;
    let error = f
        .as_scoped(vec![update_name(&feature, "renamed")])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    // An overlapping, unfiltered rule with the same action completes the union.
    let names = f
        .rule(
            &["read", "attributes"],
            Some(region(100.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;
    f.as_scoped(vec![update_name(&feature, "renamed")])
        .await
        .unwrap();
    for rule in [west, east, filtered, names] {
        f.revoke(rule).await;
    }
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn acl_revoke_takes_effect_immediately() {
    let f = fixture().await;
    let feature = uniq("revoke");
    f.seed(vec![create_op(&feature, square(110.2, 10.2, 0.1))])
        .await;
    let rule = f
        .rule(
            &["read", "geometry"],
            Some(region(110.0, 10.0, 1.0, 1.0)),
            None,
        )
        .await;
    f.as_scoped(vec![update_geometry(&feature, square(110.5, 10.5, 0.1))])
        .await
        .unwrap();
    f.revoke(rule).await;
    // The member stays restricted with no rule at all: everything is refused, not opened up.
    let error = f
        .as_scoped(vec![update_geometry(&feature, square(110.4, 10.4, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
    let error = f
        .as_scoped(vec![create_op(&uniq("revoked"), square(110.6, 10.6, 0.1))])
        .await
        .unwrap_err();
    assert_eq!(code(&error), "GIS_ACCESS_DENIED");
}
