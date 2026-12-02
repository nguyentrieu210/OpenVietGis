//! Shared synthetic route and numbering fixture for the HTTP and recovery tests.
#![allow(dead_code)]

use crate::support::{unique, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

pub(crate) fn expect((status, body): (StatusCode, Value), want: StatusCode) -> Value {
    assert_eq!(status, want, "{body}");
    body
}

/// Port of the first half of the Python test: rule, route and building over two
/// synthetic reference sources (`_seed_source`).
pub(crate) struct World {
    pub(crate) base: String,
    pub(crate) manifest: String,
    pub(crate) rule: Uuid,
    pub(crate) route: Uuid,
    pub(crate) building: Uuid,
    /// The owner's actor id (Python `world.owner_user_id`), read back from the rule audit field.
    pub(crate) actor: String,
}

pub(crate) async fn setup(env: &Env) -> World {
    let manifest = env.activate_house_numbering().await;
    let line_source = env
        .seed_source(
            "LineString",
            "route-1",
            "LINESTRING(0 0,100 0)",
            json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 0, "crs_code": 3857}),
        )
        .await;
    let point_source = env
        .seed_source(
            "Point",
            "house-1",
            "POINT(20 -10)",
            json!({"min_x": 20, "min_y": -10, "max_x": 20, "max_y": -10, "crs_code": 3857}),
        )
        .await;
    let base = env.hn();
    let rule = expect(
        env.post(
            Who::Owner,
            &format!("{base}/rules"),
            json!({
                "version": unique("test-v1"),
                "status": "authoritative",
                "authority_ref": "TEST-ONLY-AUTHORITY",
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": 50,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let route = expect(
        env.post(
            Who::Owner,
            &format!("{base}/routes"),
            json!({
                "name": unique("Tuyến thử"),
                "route_type": "street",
                "source_id": line_source.to_string(),
                "feature_id": "route-1",
                "direction_state": "forward",
                "source_label": "synthetic integration fixture",
                "status": "confirmed",
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let route_id: Uuid = route["id"].as_str().unwrap().parse().unwrap();
    let building = expect(
        env.post(
            Who::Owner,
            &format!("{base}/buildings"),
            json!({
                "route_id": route_id.to_string(),
                "source_id": point_source.to_string(),
                "feature_id": "house-1",
                "eligibility": "eligible",
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    World {
        manifest,
        rule: rule["id"].as_str().unwrap().parse().unwrap(),
        route: route_id,
        building: building["id"].as_str().unwrap().parse().unwrap(),
        actor: rule["created_by_actor_id"].as_str().unwrap().to_owned(),
        base,
    }
}

/// Preview + apply the proposed number for the world's building.
pub(crate) async fn apply_number(env: &Env, w: &World) {
    let preview = expect(
        env.post(
            Who::Owner,
            &format!("{}/previews", w.base),
            json!({
                "building_ids": [w.building.to_string()],
                "rule_id": w.rule.to_string(),
                "operation_id": Uuid::new_v4().to_string(),
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    expect(
        env.post(
            Who::Owner,
            &format!(
                "{}/previews/{}/apply",
                w.base,
                preview["id"].as_str().unwrap()
            ),
            json!({}),
        )
        .await,
        StatusCode::OK,
    );
}

async fn create_proposal(env: &Env, w: &World) -> String {
    let proposal = expect(
        env.post(
            Who::Owner,
            &format!("{}/proposals", w.base),
            json!({
                "scope_kind": "route",
                "scope_id": w.route.to_string(),
                "rule_id": w.rule.to_string(),
                "building_ids": [w.building.to_string()],
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    proposal["proposal"]["id"].as_str().unwrap().to_owned()
}

pub(crate) async fn transition(
    env: &Env,
    w: &World,
    proposal: &str,
    revision: i64,
    action: &str,
) -> Value {
    let mut body = json!({"expected_revision": revision, "action": action});
    if action == "approve" {
        body["comment"] = json!("test approval");
    }
    expect(
        env.post(
            Who::Owner,
            &format!("{}/proposals/{proposal}/transition", w.base),
            body,
        )
        .await,
        StatusCode::OK,
    )
}

/// Apply the number, then submit and approve a proposal for it.
pub(crate) async fn approve(env: &Env, w: &World) -> String {
    apply_number(env, w).await;
    let proposal = create_proposal(env, w).await;
    transition(env, w, &proposal, 1, "submit").await;
    transition(env, w, &proposal, 2, "approve").await;
    proposal
}
