//! Port of modules/house_numbering/tests/integration/test_batch_numbering.py.
//! UNVERIFIED: written without execution.

use crate::support::{self, unique, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};

async fn seed(env: &Env, fid: &str, wkt: &str, family: &str) -> String {
    let extent = json!({"min_x": 0, "min_y": -10, "max_x": 120, "max_y": 60, "crs_code": 3857});
    env.seed_source(family, fid, wkt, extent).await.to_string()
}

async fn preview(env: &Env, rule: &Value, ids: Vec<String>) -> Value {
    post_ok(
        env,
        &format!("{}/previews", env.hn()),
        json!({"building_ids": ids, "rule_id": rule["id"], "operation_id": uuid::Uuid::new_v4()}),
    )
    .await
}

async fn post_ok(env: &Env, path: &str, body: Value) -> Value {
    let (status, value) = env.post(Who::Owner, path, body).await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {value}"
    );
    value
}

/// Port of test_batch_numbering.py::test_batch_route_tree
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn batch_route_tree() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();

    let rule = post_ok(
        &env,
        &format!("{module}/rules"),
        json!({"version": unique("batch-safe"), "status": "draft", "max_distance_m": 50}),
    )
    .await;
    let root = post_ok(
        &env,
        &format!("{module}/routes"),
        json!({
            "name": "Road",
            "route_type": "street",
            "source_id": seed(&env, "R", "LINESTRING(0 0,100 0)", "LineString").await,
            "feature_id": "R",
            "direction_state": "forward",
            "status": "confirmed",
        }),
    )
    .await;
    let child = post_ok(
        &env,
        &format!("{module}/routes"),
        json!({
            "name": "Hẻm C19",
            "route_type": "alley",
            "parent_route_id": root["id"],
            "prefix": "C19",
            "source_id": seed(&env, "A", "LINESTRING(0 20,100 20)", "LineString").await,
            "feature_id": "A",
            "direction_state": "forward",
            "status": "confirmed",
        }),
    )
    .await;

    let mut ids = Vec::new();
    for (name, x, y, route) in [
        ("a", 10, -3, &root),
        ("b", 20, -3, &root),
        ("d", 30, 3, &root),
        ("e", 10, 17, &child),
        ("f", 20, 17, &child),
    ] {
        let building = post_ok(
            &env,
            &format!("{module}/buildings"),
            json!({
                "route_id": route["id"],
                "source_id": seed(&env, name, &format!("POINT({x} {y})"), "Point").await,
                "feature_id": name,
                "eligibility": "eligible",
            }),
        )
        .await;
        ids.push(building["id"].as_str().unwrap().to_owned());
    }
    let [a, b, d, e, f]: [String; 5] = ids.try_into().unwrap();
    let root_id = root["id"].as_str().unwrap();

    let (status, targets) = env
        .get(
            Who::Owner,
            &format!("{module}/numbering-targets?route_id={root_id}"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{targets}");
    assert_eq!(targets["total"], 5);
    let (_, direct) = env
        .get(
            Who::Owner,
            &format!("{module}/numbering-targets?route_id={root_id}&include_descendants=false"),
        )
        .await;
    assert_eq!(direct["total"], 3);

    let (status, dup) = env
        .post(
            Who::Owner,
            &format!("{module}/previews"),
            json!({"building_ids": [a, a], "rule_id": rule["id"], "operation_id": uuid::Uuid::new_v4()}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{dup}");

    let p = preview(
        &env,
        &rule,
        vec![f.clone(), b.clone(), e.clone(), d.clone(), a.clone()],
    )
    .await;
    assert_eq!(p["audit"]["routes"], 2, "{p}");
    assert_eq!(p["audit"]["can_save"], true, "{p}");
    assert_eq!(p["audit"]["proposed"], 5);
    assert_eq!(p["audit"]["duplicate_count"], 0);
    assert_eq!(p["audit"]["parity_error_count"], 0);
    assert_eq!(p["audit"]["ordering_error_count"], 0);
    let numbers: std::collections::BTreeMap<String, String> = p["candidate_changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["building_id"].as_str().unwrap().to_owned(),
                c["number"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected: std::collections::BTreeMap<String, String> = [
        (a.clone(), "2"),
        (b.clone(), "4"),
        (d.clone(), "1"),
        (e.clone(), "C19/2"),
        (f.clone(), "C19/4"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_owned()))
    .collect();
    assert_eq!(numbers, expected, "{p}");

    let stale = preview(&env, &rule, vec![a.clone(), b.clone()]).await;
    let (status, applied) = env
        .post(
            Who::Owner,
            &format!("{module}/previews/{}/apply", p["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    let (status, failed) = env
        .post(
            Who::Owner,
            &format!("{module}/previews/{}/apply", stale["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{failed}");

    let again = preview(&env, &rule, vec![a, b]).await;
    assert!(
        again["candidate_changes"].as_array().unwrap().is_empty(),
        "{again}"
    );
    assert_eq!(again["warnings"].as_array().unwrap().len(), 2, "{again}");
    let (_, after) = env
        .get(
            Who::Owner,
            &format!("{module}/numbering-targets?route_id={root_id}"),
        )
        .await;
    assert_eq!(after["total"], 0);
}
