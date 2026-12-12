use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

#[path = "../../../../crates/ovg-storage/tests/common/mod.rs"]
pub(super) mod common;

use crate::numbering_fixture::{expect, setup};
use crate::support::{self, Env, Who};

async fn event_rows(env: &Env, assignment: Uuid) -> Vec<Value> {
    sqlx::query_scalar(
        "SELECT to_jsonb(e) FROM house_numbering.assignment_outbox e
         WHERE organization_id=$1 AND project_id=$2 AND assignment_id=$3
         ORDER BY assignment_revision",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(assignment)
    .fetch_all(&env.admin)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostGIS fixture (see support.rs); mutates it"]
async fn survey_assignment_outbox_records_only_committed_eligible_changes() {
    let seed = common::seed().await;
    let admin = sqlx::PgPool::connect(&std::env::var("OVG_HN_TEST_ADMIN_URL").unwrap())
        .await
        .unwrap();
    let (owner, member) = (seed.a.0, seed.b.0);
    let [owner_cookie, member_cookie] = seed.tokens.map(|token| format!("ovg_session={token}"));
    let env = support::from_fixture_parts(
        seed.pool,
        admin,
        seed.org,
        seed.project,
        [owner_cookie, member_cookie, String::new()],
        None,
    );
    let membership = crate::extension_portability::membership_id(&env, member).await;

    let world = setup(&env).await;
    let scope = world.route;
    let assignments = format!("{}/assignments", env.hn());
    let body = |assignee| {
        json!({
            "scope_kind": "route",
            "scope_id": scope,
            "assignee_actor_id": assignee,
            "starts_on": "2026-01-01",
        })
    };
    expect(
        env.post(Who::Owner, &assignments, body(Uuid::new_v4()))
            .await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    sqlx::query("UPDATE org.resource_grants SET role='viewer' WHERE membership_id=$1")
        .bind(membership)
        .execute(&env.admin)
        .await
        .unwrap();
    expect(
        env.post(Who::Owner, &assignments, body(member)).await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );

    sqlx::query("UPDATE org.resource_grants SET role='editor' WHERE membership_id=$1")
        .bind(membership)
        .execute(&env.admin)
        .await
        .unwrap();
    expect(
        env.post(Who::Member, &assignments, body(owner)).await,
        StatusCode::FORBIDDEN,
    );
    let created = expect(
        env.post(Who::Owner, &assignments, body(owner)).await,
        StatusCode::CREATED,
    );
    let id: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(created["revision"], 1);
    assert_eq!(event_rows(&env, id).await.len(), 1);

    let path = format!("{assignments}/{id}");
    let change =
        |revision, assignee| json!({"expected_revision": revision, "assignee_actor_id": assignee});
    let other = crate::extension_portability::fresh_project(&env).await;
    expect(
        env.post(
            Who::Owner,
            &format!("{}/extensions/activations", other.project),
            json!({"manifest_id": world.manifest}),
        )
        .await,
        StatusCode::CREATED,
    );
    let other_path = format!("{}/modules/house-numbering/assignments/{id}", other.project);
    expect(
        env.patch(Who::Owner, &other_path, change(1, owner)).await,
        StatusCode::CONFLICT,
    );
    for (before, assignee) in [(1, member), (2, owner), (3, owner)] {
        let updated = expect(
            env.patch(Who::Owner, &path, change(before, assignee)).await,
            StatusCode::OK,
        );
        assert_eq!(updated["revision"], before + 1);
    }
    expect(
        env.patch(Who::Owner, &path, change(2, member)).await,
        StatusCode::CONFLICT,
    );

    sqlx::query("UPDATE org.organization_memberships SET status='suspended' WHERE id=$1")
        .bind(membership)
        .execute(&env.admin)
        .await
        .unwrap();
    expect(
        env.patch(Who::Owner, &path, change(4, member)).await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    let persisted: (i64, Uuid) = sqlx::query_as(
        "SELECT revision, assignee_actor_id FROM house_numbering.assignments WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(persisted, (4, owner));

    let events = event_rows(&env, id).await;
    assert_eq!(events.len(), 3);
    let mut event_ids = std::collections::HashSet::new();
    for (event, revision) in events.iter().zip(1..) {
        assert_eq!(event.as_object().unwrap().len(), 8, "{event}");
        let event_id = event["id"].as_str().unwrap().parse::<Uuid>().unwrap();
        assert!(event_ids.insert(event_id));
        assert_eq!(event["version"], 1);
        assert_eq!(event["kind"], "survey_assigned");
        assert_eq!(event["assignment_id"], json!(id));
        assert_eq!(event["assignment_revision"], revision);
        assert_eq!(event["organization_id"], json!(env.org));
        assert_eq!(event["project_id"], json!(env.project));
        assert!(event["occurred_at"].is_string());
    }
    let legacy = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO house_numbering.assignments (
            id,organization_id,project_id,scope_kind,scope_id,assignee_actor_id,
            starts_on,revision,created_by_actor_id,created_at,updated_at
         ) VALUES ($1,$2,$3,'route',$4,$5,'2026-01-01',7,$6,now(),now())",
    )
    .bind(legacy)
    .bind(env.org)
    .bind(env.project)
    .bind(scope)
    .bind(member)
    .bind(owner)
    .execute(&env.admin)
    .await
    .unwrap();
    assert!(event_rows(&env, legacy).await.is_empty());

    // Reserve the next event version in the disposable fixture to force a real
    // insertion error after the assignment update in the same transaction.
    let reserved: Uuid = sqlx::query_scalar(
        "INSERT INTO house_numbering.assignment_outbox
            (organization_id,project_id,assignment_id,assignment_revision,occurred_at)
         VALUES ($1,$2,$3,8,now()) RETURNING id",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(legacy)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    let legacy_path = format!("{assignments}/{legacy}");
    expect(
        env.patch(Who::Owner, &legacy_path, change(7, owner)).await,
        StatusCode::INTERNAL_SERVER_ERROR,
    );
    let unchanged: (i64, Uuid) = sqlx::query_as(
        "SELECT revision,assignee_actor_id FROM house_numbering.assignments WHERE id=$1",
    )
    .bind(legacy)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(unchanged, (7, member));
    sqlx::query("DELETE FROM house_numbering.assignment_outbox WHERE id=$1")
        .bind(reserved)
        .execute(&env.admin)
        .await
        .unwrap();
    let upgraded = expect(
        env.patch(Who::Owner, &legacy_path, change(7, owner)).await,
        StatusCode::OK,
    );
    assert_eq!(upgraded["revision"], 8);
    let legacy_events = event_rows(&env, legacy).await;
    assert_eq!(legacy_events.len(), 1);
    assert_eq!(legacy_events[0]["assignment_revision"], 8);
    assert_ne!(legacy_events[0]["id"], json!(reserved));

    let (assignment_count, journal_count, runtime_append_only, scope_enforced) =
        sqlx::query_as::<_, (i64, i64, bool, bool)>(
        "SELECT
            (SELECT count(*) FROM house_numbering.assignments WHERE scope_id=$1),
            (SELECT count(*) FROM extensions.integration_events WHERE resource_id=$2),
            (has_table_privilege('openvietgis_runtime', 'house_numbering.assignment_outbox', 'INSERT')
             AND NOT has_table_privilege('openvietgis_runtime', 'house_numbering.assignment_outbox',
             'SELECT, UPDATE, DELETE, TRUNCATE')),
            (SELECT relrowsecurity AND relforcerowsecurity FROM pg_class
             WHERE oid='house_numbering.assignment_outbox'::regclass)",
    )
    .bind(scope)
    .bind(id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(
        (
            assignment_count,
            journal_count,
            runtime_append_only,
            scope_enforced
        ),
        (2, 0, true, true)
    );
}
