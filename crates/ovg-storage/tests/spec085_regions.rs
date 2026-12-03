//! SPEC 085 §07 region qualification against real PostGIS.
//!
//! Always ignored: needs a disposable database migrated through 0071 and OVG085_TEST_ISOLATED=1
//! (it creates regions, assignments and grant rules; never run it on live or shared data).
//! Variables (all OVG085_TEST_*):
//! - RUNTIME_URL: runtime-role connection to the migrated database.
//! - ORG, PROJECT: an active project; ADMIN and ADMIN_SESSION: a human with organization
//!   authorization.manage_grants and project.manage there.
//! - MEMBER: an active organization member (assignment target); LAYER: a layer id in PROJECT.
//! - OTHER_ORG, OTHER_PROJECT, OTHER_ADMIN, OTHER_ADMIN_SESSION: the same for a second tenant.
//!
//! Each test uses its own region codes, so the tests can run in any order on one fixture.
use ovg_storage::editing::EditError;
use ovg_storage::gis_access::regions::{
    self, Actor, AssignmentInput, RegionGrantInput, RegionInput, RegionUpdate,
};
use ovg_storage::gis_access::revoke_rule;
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

struct Tenant {
    org: Uuid,
    project: Uuid,
    admin: Uuid,
    session: Uuid,
}

struct Fixture {
    pool: DbPool,
    a: Tenant,
    b: Tenant,
    member: Uuid,
    layer: Uuid,
}

async fn fixture() -> Fixture {
    Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
            .await
            .unwrap(),
        a: Tenant {
            org: id("ORG"),
            project: id("PROJECT"),
            admin: id("ADMIN"),
            session: id("ADMIN_SESSION"),
        },
        b: Tenant {
            org: id("OTHER_ORG"),
            project: id("OTHER_PROJECT"),
            admin: id("OTHER_ADMIN"),
            session: id("OTHER_ADMIN_SESSION"),
        },
        member: id("MEMBER"),
        layer: id("LAYER"),
    }
}

impl Fixture {
    /// Same gate the HTTP admin scope applies before any region function runs.
    async fn admin(&self, t: &Tenant) -> TenantTx {
        let mut tx = TenantTx::begin(&self.pool, t.admin, t.session, "admin")
            .await
            .unwrap();
        tx.member(t.org, true, false).await.unwrap();
        tx.require(t.org, None, None, AUTHORIZATION_MANAGE_GRANTS)
            .await
            .unwrap();
        tx.require(t.org, None, Some(t.project), PROJECT_MANAGE)
            .await
            .unwrap();
        tx.bind_admin_project(t.org, t.project, true).await.unwrap();
        tx
    }

    async fn create(&self, t: &Tenant, code: &str, boundary: Value) -> Result<Uuid, EditError> {
        let mut tx = self.admin(t).await;
        let input: RegionInput = serde_json::from_value(
            json!({"code": code, "name": format!("Region {code}"), "boundary": boundary}),
        )
        .unwrap();
        let actor = Actor {
            id: t.admin,
            display: "admin",
        };
        let region = regions::create(&mut tx, t.org, t.project, &actor, &input).await;
        if region.is_ok() {
            tx.commit().await.unwrap();
        }
        region
    }

    async fn update(&self, t: &Tenant, region: Uuid, body: Value) -> Result<i32, EditError> {
        let mut tx = self.admin(t).await;
        let input: RegionUpdate = serde_json::from_value(body).unwrap();
        let actor = Actor {
            id: t.admin,
            display: "admin",
        };
        let revision = regions::update(&mut tx, t.org, t.project, region, &actor, &input).await;
        if revision.is_ok() {
            tx.commit().await.unwrap();
        }
        revision
    }

    async fn list(&self, t: &Tenant) -> Vec<Value> {
        let mut tx = self.admin(t).await;
        let body = regions::list(&mut tx, t.org, t.project).await.unwrap();
        body["items"].as_array().unwrap().clone()
    }

    async fn region(&self, t: &Tenant, region: Uuid) -> Value {
        self.list(t)
            .await
            .into_iter()
            .find(|r| r["id"] == json!(region))
            .expect("region is listed")
    }
}

fn square(x: f64, y: f64, size: f64) -> Value {
    json!({"type": "Polygon", "coordinates": [[
        [x, y], [x + size, y], [x + size, y + size], [x, y + size], [x, y]]]})
}

fn status(error: &EditError) -> u16 {
    match error {
        EditError::Platform { status, .. } => *status,
        EditError::Detail(status, _) => *status,
        other => panic!("unexpected error class: {other:?}"),
    }
}

fn unique(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4().simple())
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn polygon_with_hole_multipolygon_and_invalid_shapes() {
    let f = fixture().await;
    let hole = json!({"type": "Polygon", "coordinates": [
        [[100.0, 10.0], [110.0, 10.0], [110.0, 20.0], [100.0, 20.0], [100.0, 10.0]],
        [[103.0, 13.0], [103.0, 16.0], [106.0, 16.0], [106.0, 13.0], [103.0, 13.0]]]});
    let with_hole = f.create(&f.a, &unique("hole"), hole).await.unwrap();
    let multi = json!({"type": "MultiPolygon", "coordinates": [
        square(100.0, 0.0, 1.0)["coordinates"], square(102.0, 0.0, 1.0)["coordinates"]]});
    let multi_id = f.create(&f.a, &unique("multi"), multi).await.unwrap();

    // The stored boundary is the exact shape: a point inside the hole is NOT covered, one in the
    // ring is, and both parts of the multipolygon are kept.
    let mut tx = f.admin(&f.a).await;
    let (in_hole, in_ring, parts): (bool, bool, i32) = sqlx::query_as(
        "SELECT ST_CoveredBy(ST_SetSRID(ST_MakePoint(104.5, 14.5), 4326), h.boundary),
                ST_CoveredBy(ST_SetSRID(ST_MakePoint(101.0, 11.0), 4326), h.boundary),
                ST_NumGeometries(m.boundary)
         FROM gis_access.regions h, gis_access.regions m
         WHERE h.organization_id=$1 AND h.project_id=$2 AND h.id=$3
           AND m.organization_id=$1 AND m.project_id=$2 AND m.id=$4",
    )
    .bind(f.a.org)
    .bind(f.a.project)
    .bind(with_hole)
    .bind(multi_id)
    .fetch_one(&mut **tx.tx_mut())
    .await
    .unwrap();
    assert!(!in_hole && in_ring && parts == 2);
    tx.commit().await.unwrap();

    // Self-intersecting, out-of-range and empty boundaries are 422 and leave nothing behind.
    let bowtie = json!({"type": "Polygon", "coordinates": [[
        [0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0], [0.0, 0.0]]]});
    let out_of_range = square(179.0, 0.0, 5.0);
    let empty = json!({"type": "MultiPolygon", "coordinates": []});
    for bad in [bowtie, out_of_range, empty] {
        let code = unique("bad");
        let error = f.create(&f.a, &code, bad).await.unwrap_err();
        assert_eq!(status(&error), 422);
        assert!(!f.list(&f.a).await.iter().any(|r| r["code"] == json!(code)));
    }
    // A duplicate code in one project is 409.
    let code = unique("dup");
    f.create(&f.a, &code, square(0.0, 0.0, 1.0)).await.unwrap();
    let error = f
        .create(&f.a, &code, square(5.0, 5.0, 1.0))
        .await
        .unwrap_err();
    assert_eq!(status(&error), 409);
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn touching_and_overlapping_regions_are_both_allowed_and_boundary_is_covered() {
    let f = fixture().await;
    let left = f
        .create(&f.a, &unique("left"), square(50.0, 5.0, 1.0))
        .await
        .unwrap();
    // Shares the whole edge x = 51 with `left`.
    let right = f
        .create(&f.a, &unique("right"), square(51.0, 5.0, 1.0))
        .await
        .unwrap();
    // Overlaps both.
    let over = f
        .create(&f.a, &unique("over"), square(50.5, 5.0, 1.0))
        .await
        .unwrap();
    for region in [left, right, over] {
        assert_eq!(f.region(&f.a, region).await["boundary_revision"], 1);
    }
    // Regions are identity, not exclusion; the boundary itself is covered (grant predicate).
    let mut tx = f.admin(&f.a).await;
    let (on_edge, outside): (bool, bool) = sqlx::query_as(
        "SELECT ST_CoveredBy(ST_SetSRID(ST_MakePoint(51.0, 5.5), 4326), boundary),
                ST_CoveredBy(ST_SetSRID(ST_MakePoint(49.99, 5.5), 4326), boundary)
         FROM gis_access.regions WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(f.a.org)
    .bind(f.a.project)
    .bind(left)
    .fetch_one(&mut **tx.tx_mut())
    .await
    .unwrap();
    assert!(on_edge && !outside);
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn tenant_b_cannot_see_or_change_tenant_a_regions() {
    let f = fixture().await;
    let region = f
        .create(&f.a, &unique("tenant-a"), square(60.0, 5.0, 1.0))
        .await
        .unwrap();
    assert!(!f.list(&f.b).await.iter().any(|r| r["id"] == json!(region)));

    // Under B's own scope, A's region id is simply absent: 404 for every operation.
    let update = f
        .update(
            &f.b,
            region,
            json!({"expected_boundary_revision": 1, "name": "stolen"}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&update), 404);
    let mut tx = f.admin(&f.b).await;
    let history = regions::history(&mut tx, f.b.org, f.b.project, region)
        .await
        .unwrap_err();
    assert_eq!(status(&history), 404);
    let actor = Actor {
        id: f.b.admin,
        display: "admin",
    };
    let assign: AssignmentInput = serde_json::from_value(json!({"user_id": f.member})).unwrap();
    let error = regions::assign(&mut tx, f.b.org, f.b.project, region, &actor, &assign)
        .await
        .unwrap_err();
    assert_eq!(status(&error), 404);
    drop(tx);

    // Addressing A's organization from B's session never gets as far as a region.
    let mut cross = TenantTx::begin(&f.pool, f.b.admin, f.b.session, "admin")
        .await
        .unwrap();
    assert!(cross.member(f.a.org, true, false).await.is_err());
    drop(cross);
    // A's region is untouched.
    assert_ne!(f.region(&f.a, region).await["name"], "stolen");
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn archive_needs_revoked_grants_and_a_restored_region_can_be_granted_again() {
    let f = fixture().await;
    let region = f
        .create(&f.a, &unique("archive"), square(70.0, 5.0, 1.0))
        .await
        .unwrap();
    let mut tx = f.admin(&f.a).await;
    let actor = Actor {
        id: f.a.admin,
        display: "admin",
    };
    let grant: RegionGrantInput = serde_json::from_value(
        json!({"user_id": f.member, "layer_id": f.layer, "actions": ["read"]}),
    )
    .unwrap();
    let rule = regions::grant(&mut tx, f.a.org, f.a.project, region, &actor, &grant)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(f.region(&f.a, region).await["grant_rule_ids"]
        .as_array()
        .unwrap()
        .contains(&json!(rule)));

    // Archiving while a grant is active is refused and nothing changes.
    let error = f
        .update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 1, "status": "archived"}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&error), 409);
    assert_eq!(f.region(&f.a, region).await["status"], "active");

    // Revoke, then archive; an archived region takes no new grant, assignment or boundary.
    let mut tx = f.admin(&f.a).await;
    revoke_rule(&mut tx, f.a.org, f.a.project, f.a.admin, "admin", rule)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    f.update(
        &f.a,
        region,
        json!({"expected_boundary_revision": 1, "status": "archived"}),
    )
    .await
    .unwrap();
    let mut tx = f.admin(&f.a).await;
    let error = regions::grant(&mut tx, f.a.org, f.a.project, region, &actor, &grant)
        .await
        .unwrap_err();
    assert_eq!(status(&error), 409);
    // Release the denied request's organization lock before opening the next admin scope.
    drop(tx);
    let frozen = f
        .update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 1, "boundary": square(70.0, 6.0, 1.0)}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&frozen), 409);
    f.update(
        &f.a,
        region,
        json!({"expected_boundary_revision": 1, "status": "active"}),
    )
    .await
    .unwrap();
    assert_eq!(f.region(&f.a, region).await["status"], "active");
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn boundary_history_keeps_every_replaced_revision_and_is_append_only() {
    let f = fixture().await;
    let region = f
        .create(&f.a, &unique("history"), square(80.0, 5.0, 1.0))
        .await
        .unwrap();
    // A rename keeps the boundary revision but still snapshots the row it replaced.
    f.update(
        &f.a,
        region,
        json!({"expected_boundary_revision": 1, "name": "renamed"}),
    )
    .await
    .unwrap();
    assert_eq!(
        f.update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 1, "boundary": square(80.0, 6.0, 1.0)})
        )
        .await
        .unwrap(),
        2
    );
    // A stale revision is 409 and records nothing.
    let stale = f
        .update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 1, "boundary": square(80.0, 7.0, 1.0)}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&stale), 409);
    assert_eq!(
        f.update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 2, "boundary": square(80.0, 8.0, 1.0)})
        )
        .await
        .unwrap(),
        3
    );

    let mut tx = f.admin(&f.a).await;
    let history = regions::history(&mut tx, f.a.org, f.a.project, region)
        .await
        .unwrap();
    let items = history["items"].as_array().unwrap();
    // Current, then a snapshot per update, newest first: boundary change 2 (rev 2), boundary
    // change 1 (rev 1, renamed), and the rename itself (rev 1, original name).
    let revisions: Vec<i64> = items
        .iter()
        .map(|i| i["boundary_revision"].as_i64().unwrap())
        .collect();
    assert_eq!(revisions, [3, 2, 1, 1]);
    assert_eq!(items[0]["current"], true);
    assert_eq!(items[1]["replaced_by"], json!(f.a.admin));
    assert_eq!(items[2]["name"], "renamed");
    // Stored as a MultiPolygon: coordinates[polygon][ring][point][axis]; GeoJSON from PostGIS
    // writes 80, not 80.0, so compare as numbers rather than as JSON values.
    let first_point = &items[3]["boundary"]["coordinates"][0][0][0];
    assert_eq!(
        (first_point[0].as_f64(), first_point[1].as_f64()),
        (Some(80.0), Some(5.0))
    );
    assert_ne!(
        items[3]["name"], "renamed",
        "the first snapshot keeps the original name"
    );
    assert!(items.iter().all(|i| i["status"] == "active"));
    tx.commit().await.unwrap();

    // The runtime role may add history but never change or remove it.
    for statement in [
        "DELETE FROM gis_access.region_revisions",
        "UPDATE gis_access.region_revisions SET name = 'x'",
    ] {
        let mut tx = f.admin(&f.a).await;
        assert!(
            sqlx::query(statement)
                .execute(&mut **tx.tx_mut())
                .await
                .is_err(),
            "{statement}"
        );
    }
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn a_validity_window_end_can_be_cleared_kept_replaced_and_not_both() {
    let f = fixture().await;
    let region = unique("window");
    let id = f
        .create(&f.a, &region, square(90.0, 5.0, 1.0))
        .await
        .unwrap();
    let start = "2030-01-01T00:00:00Z";
    let end = "2031-01-01T00:00:00Z";
    f.update(
        &f.a,
        id,
        json!({"expected_boundary_revision": 1, "valid_from": start, "valid_until": end}),
    )
    .await
    .unwrap();
    // Absent keeps both ends.
    f.update(
        &f.a,
        id,
        json!({"expected_boundary_revision": 1, "name": "kept"}),
    )
    .await
    .unwrap();
    let kept = f.region(&f.a, id).await;
    assert!(kept["valid_from"].is_string() && kept["valid_until"].is_string());
    // Clearing one end leaves the other.
    f.update(
        &f.a,
        id,
        json!({"expected_boundary_revision": 1, "clear_valid_until": true}),
    )
    .await
    .unwrap();
    let cleared = f.region(&f.a, id).await;
    assert!(cleared["valid_from"].is_string() && cleared["valid_until"].is_null());
    // Setting and clearing the same end is ambiguous; an empty window is refused.
    let both = f
        .update(
            &f.a,
            id,
            json!({"expected_boundary_revision": 1, "valid_from": start, "clear_valid_from": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&both), 422);
    let empty = f
        .update(
            &f.a,
            id,
            json!({"expected_boundary_revision": 1, "valid_until": "2029-01-01T00:00:00Z"}),
        )
        .await
        .unwrap_err();
    assert_eq!(status(&empty), 422);
    f.update(
        &f.a,
        id,
        json!({"expected_boundary_revision": 1, "clear_valid_from": true}),
    )
    .await
    .unwrap();
    let open = f.region(&f.a, id).await;
    assert!(open["valid_from"].is_null() && open["valid_until"].is_null());
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn assignment_view_lists_only_the_callers_work_and_never_the_boundary() {
    let f = fixture().await;
    let live = f
        .create(&f.a, &unique("mine-live"), square(20.0, 5.0, 1.0))
        .await
        .unwrap();
    let past = f
        .create(&f.a, &unique("mine-past"), square(21.0, 5.0, 1.0))
        .await
        .unwrap();
    let revoked = f
        .create(&f.a, &unique("mine-revoked"), square(22.0, 5.0, 1.0))
        .await
        .unwrap();
    let unassigned = f
        .create(&f.a, &unique("mine-none"), square(23.0, 5.0, 1.0))
        .await
        .unwrap();

    let actor = Actor {
        id: f.a.admin,
        display: "admin",
    };
    let mut tx = f.admin(&f.a).await;
    let assign = |region: Uuid, body: Value| {
        let input: AssignmentInput = serde_json::from_value(body).unwrap();
        (region, input)
    };
    let work = [
        assign(live, json!({"user_id": f.member})),
        assign(
            past,
            json!({"user_id": f.member,
            "valid_from": "2020-01-01T00:00:00Z", "valid_until": "2020-02-01T00:00:00Z"}),
        ),
        assign(revoked, json!({"user_id": f.member})),
    ];
    let mut revoke = None;
    for (region, input) in &work {
        let assignment = regions::assign(&mut tx, f.a.org, f.a.project, *region, &actor, input)
            .await
            .unwrap();
        if *region == revoked {
            revoke = Some(assignment);
        }
    }
    regions::unassign(
        &mut tx,
        f.a.org,
        f.a.project,
        revoked,
        revoke.unwrap(),
        &actor,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let mut tx = f.admin(&f.a).await;
    let mine = regions::mine(&mut tx, f.a.org, f.a.project, f.member)
        .await
        .unwrap();
    let items = mine["items"].as_array().unwrap();
    let find = |region: Uuid| items.iter().find(|i| i["id"] == json!(region));
    assert_eq!(find(live).unwrap()["expired"], false);
    assert_eq!(find(past).unwrap()["expired"], true);
    assert!(find(revoked).is_none() && find(unassigned).is_none());
    for item in items {
        let keys: Vec<&str> = item
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(
            !keys.contains(&"boundary") && !keys.contains(&"assignments"),
            "{keys:?}"
        );
    }
    // A person with no assignment sees an empty list: assignment is per person.
    let nobody = regions::mine(&mut tx, f.a.org, f.a.project, Uuid::new_v4())
        .await
        .unwrap();
    assert!(nobody["items"].as_array().unwrap().is_empty());
}

async fn permission_epoch(f: &Fixture) -> i64 {
    let mut tx = f.admin(&f.a).await;
    sqlx::query_scalar(
        "SELECT COALESCE((SELECT permission_epoch FROM integration_hub.project_event_counters
                           WHERE organization_id=$1 AND project_id=$2), 1)",
    )
    .bind(f.a.org)
    .bind(f.a.project)
    .fetch_one(&mut **tx.tx_mut())
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a migrated disposable database"]
async fn boundary_change_moves_linked_rules_and_bumps_the_permission_epoch() {
    let f = fixture().await;
    let region = f
        .create(&f.a, &unique("moves"), square(30.0, 5.0, 1.0))
        .await
        .unwrap();
    let mut tx = f.admin(&f.a).await;
    let actor = Actor {
        id: f.a.admin,
        display: "admin",
    };
    let grant: RegionGrantInput = serde_json::from_value(
        json!({"user_id": f.member, "layer_id": f.layer, "actions": ["read"]}),
    )
    .unwrap();
    let rule = regions::grant(&mut tx, f.a.org, f.a.project, region, &actor, &grant)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // A rename (no boundary change) moves no rule and leaves the epoch alone.
    let epoch = permission_epoch(&f).await;
    f.update(
        &f.a,
        region,
        json!({"expected_boundary_revision": 1, "name": "renamed"}),
    )
    .await
    .unwrap();
    assert_eq!(permission_epoch(&f).await, epoch);

    // A boundary change re-points the rule to the new boundary and revision, and bumps the
    // epoch so offline packages revalidate; the audit event counts the moved rule.
    assert_eq!(
        f.update(
            &f.a,
            region,
            json!({"expected_boundary_revision": 1, "boundary": square(30.0, 5.0, 2.0)})
        )
        .await
        .unwrap(),
        2
    );
    assert!(
        permission_epoch(&f).await > epoch,
        "linked rules moved: the epoch must advance"
    );
    let mut tx = f.admin(&f.a).await;
    let (revision, same_shape): (i32, bool) = sqlx::query_as(
        "SELECT g.region_revision, ST_Equals(g.region, r.boundary)
         FROM gis_access.rules g JOIN gis_access.regions r
           ON r.organization_id=g.organization_id AND r.project_id=g.project_id AND r.id=g.region_id
         WHERE g.organization_id=$1 AND g.project_id=$2 AND g.id=$3",
    )
    .bind(f.a.org)
    .bind(f.a.project)
    .bind(rule)
    .fetch_one(&mut **tx.tx_mut())
    .await
    .unwrap();
    assert_eq!(revision, 2);
    assert!(
        same_shape,
        "the rule's spatial condition is the new boundary"
    );
    let moved: Option<String> = sqlx::query_scalar(
        "SELECT metadata->>'rules_moved' FROM audit.audit_events
         WHERE organization_id=$1 AND resource_id=$2 AND action='gis_access.region_updated'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(f.a.org)
    .bind(region)
    .fetch_one(&mut **tx.tx_mut())
    .await
    .unwrap();
    assert_eq!(moved.as_deref(), Some("1"));
    tx.commit().await.unwrap();

    // A region with no linked rule changes its boundary without touching the epoch.
    let bare = f
        .create(&f.a, &unique("bare"), square(35.0, 5.0, 1.0))
        .await
        .unwrap();
    let epoch = permission_epoch(&f).await;
    f.update(
        &f.a,
        bare,
        json!({"expected_boundary_revision": 1, "boundary": square(35.0, 5.0, 2.0)}),
    )
    .await
    .unwrap();
    assert_eq!(permission_epoch(&f).await, epoch);
}
