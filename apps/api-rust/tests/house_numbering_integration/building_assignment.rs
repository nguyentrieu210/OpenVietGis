//! Port of modules/house_numbering/tests/integration/test_building_assignment_api.py.
//! UNVERIFIED: written without execution.
//!
//! DIFF: the Python test ran on a fresh database, so its audit/preview/apply calls covered
//! every unrouted building. The Rust fixture is shared, so every call here is scoped with
//! `source_id` (all building features live in ONE Point source, extra features are inserted
//! through the admin pool) and road names / route codes carry a random tag.

use crate::support::{self, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn extent() -> Value {
    json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 100, "crs_code": 3857})
}

async fn set_attrs(env: &Env, source: Uuid, fid: &str, attrs: &Value) {
    sqlx::query(
        "UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2 AND feature_id=$3",
    )
    .bind(attrs)
    .bind(source)
    .bind(fid)
    .execute(&env.admin)
    .await
    .unwrap();
}

/// Same row shape as `Env::seed_source`, but another feature of an existing source.
async fn add_feature(env: &Env, source: Uuid, fid: &str, wkt: &str, attrs: &Value) {
    let (content, schema) = ("a".repeat(64), "b".repeat(64));
    sqlx::query(
        "INSERT INTO spatial.reference_features (
            organization_id,project_id,source_id,feature_id,attributes,geometry,
            geometry_state,content_revision,schema_revision
         ) VALUES ($1,$2,$3,$4,$5::jsonb,ST_GeomFromText($6,3857),'present',$7,$8)",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(source)
    .bind(fid)
    .bind(attrs)
    .bind(wkt)
    .bind(&content)
    .bind(&schema)
    .execute(&env.admin)
    .await
    .unwrap();
}

async fn seed_line(env: &Env, fid: &str, wkt: &str, attrs: Value) -> Uuid {
    let source = env.seed_source("LineString", fid, wkt, extent()).await;
    set_attrs(env, source, fid, &attrs).await;
    source
}

async fn post_status(env: &Env, path: &str, body: Value, want: StatusCode) -> Value {
    let (status, value) = env.post(Who::Owner, path, body).await;
    assert_eq!(status, want, "{path}: {value}");
    value
}

async fn create_route(env: &Env, module: &str, body: Value) -> Value {
    post_status(env, &format!("{module}/routes"), body, StatusCode::CREATED).await
}

async fn create_building(env: &Env, module: &str, source: Uuid, fid: &str, route: Value) -> String {
    let body = json!({"route_id": route, "source_id": source.to_string(), "feature_id": fid});
    let created = post_status(
        env,
        &format!("{module}/buildings"),
        body,
        StatusCode::CREATED,
    )
    .await;
    created["id"].as_str().unwrap().to_owned()
}

async fn buildings_by_id(env: &Env, module: &str) -> HashMap<String, Value> {
    let (status, list) = env.get(Who::Owner, &format!("{module}/buildings")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["id"].as_str().unwrap().to_owned(), b.clone()))
        .collect()
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["building_id"].as_str().unwrap().to_owned())
        .collect()
}

/// Port of test_building_assignment_api.py::test_assignment_prefers_address_over_nearest_and_never_overwrites
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn assignment_prefers_address_over_nearest_and_never_overwrites() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let tag = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let road_plain = format!("Nguyen Van Linh {tag}");
    let road_accent = format!("Nguyễn Văn Linh {tag}");
    let legacy_code = format!("legacy{tag}");

    let main_source = seed_line(&env, "main", "LINESTRING(0 0,100 0)", json!({})).await;
    let alley_source = seed_line(&env, "branch", "LINESTRING(50 0,50 80)", json!({})).await;
    let main = create_route(
        &env,
        &module,
        json!({
            "name": format!("Đường Nguyễn Văn Linh {tag}"),
            "route_type": "street",
            "parent_route_id": null,
            "prefix": null,
            "source_id": main_source.to_string(),
            "feature_id": "main",
            "direction_state": "forward",
            "source_label": "HN019 edge fixture",
            "status": "confirmed",
        }),
    )
    .await;
    let alley = create_route(
        &env,
        &module,
        json!({
            "name": "Hẻm 155",
            "route_type": "alley",
            "parent_route_id": main["id"],
            "prefix": "155",
            "source_id": alley_source.to_string(),
            "feature_id": "branch",
            "direction_state": "forward",
            "source_label": "HN019 edge fixture",
            "status": "confirmed",
        }),
    )
    .await;

    // One Point source holds every building feature so audit/preview can be scoped to it.
    let points = env
        .seed_source("Point", "b1", "POINT(55 2)", extent())
        .await;
    set_attrs(
        &env,
        points,
        "b1",
        &json!({"ten_duong": road_plain, "hem": "155"}),
    )
    .await;
    for (fid, wkt, attrs) in [
        (
            "b2",
            "POINT(20 3)",
            json!({"ten_duong": road_accent, "hem": ""}),
        ),
        ("b3", "POINT(54 5)", json!({})),
        (
            "b4",
            "POINT(22 4)",
            json!({"ten_duong": road_accent, "hem": "155"}),
        ),
        (
            "b5",
            "POINT(50 52)",
            json!({"ten_duong": road_accent, "hem": "77", "tuyen_id": legacy_code}),
        ),
        (
            "b6",
            "POINT(30 5)",
            json!({"ten_duong": road_accent, "hem": ""}),
        ),
    ] {
        add_feature(&env, points, fid, wkt, &attrs).await;
    }
    let mut buildings = HashMap::new();
    for (fid, route) in [
        ("b1", Value::Null),
        ("b2", Value::Null),
        ("b3", Value::Null),
        ("b4", main["id"].clone()),
    ] {
        buildings.insert(
            fid,
            create_building(&env, &module, points, fid, route).await,
        );
    }
    let (b1, b2, b3, b4) = (
        &buildings["b1"],
        &buildings["b2"],
        &buildings["b3"],
        &buildings["b4"],
    );

    let scope = json!({"limit": 100, "max_distance_m": 80, "source_id": points.to_string()});
    let preview = post_status(
        &env,
        &format!("{module}/building-assignment/preview"),
        scope.clone(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(preview["counts"]["high"], 2, "{preview}");
    assert_eq!(preview["counts"]["low"], 1, "{preview}");
    let rows: HashMap<String, Value> = preview["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["feature_id"].as_str().unwrap().to_owned(), r.clone()))
        .collect();
    let mut keys: Vec<_> = rows.keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["b1", "b2", "b3"]);
    assert_eq!(rows["b1"]["suggested_route_id"], alley["id"]);
    // Candidates are address-first: the alley (further away) outranks the nearer main road.
    // Looked up by route id because other tests' routes may also sit near the origin.
    let cands = rows["b1"]["candidates"].as_array().unwrap();
    assert_eq!(cands[0]["route_id"], alley["id"]);
    let dist = |id: &Value| {
        cands.iter().find(|c| &c["route_id"] == id).unwrap()["distance_m"]
            .as_f64()
            .unwrap()
    };
    assert!(dist(&alley["id"]) > dist(&main["id"]));
    assert!(rows["b3"]["suggested_route_id"].is_null());
    let listed = buildings_by_id(&env, &module).await;
    for id in [b1, b2, b3] {
        assert!(listed[id]["route_id"].is_null(), "preview must not write");
    }

    // Stale token is refused.
    post_status(
        &env,
        &format!("{module}/building-assignment/apply"),
        json!({
            "limit": 100, "max_distance_m": 80, "source_id": points.to_string(),
            "preview_token": "0".repeat(64),
            "assignments": {b1: alley["id"]},
        }),
        StatusCode::CONFLICT,
    )
    .await;
    let applied = post_status(
        &env,
        &format!("{module}/building-assignment/apply"),
        json!({
            "limit": 100, "max_distance_m": 80, "source_id": points.to_string(),
            "preview_token": preview["preview_token"],
            "assignments": {b1: alley["id"], b2: main["id"]},
        }),
        StatusCode::OK,
    )
    .await;
    assert_eq!(applied["assigned"], 2);
    let after = buildings_by_id(&env, &module).await;
    assert_eq!(after[b1]["route_id"], alley["id"]);
    assert_eq!(after[b2]["route_id"], main["id"]);
    assert!(after[b3]["route_id"].is_null());
    assert_eq!(
        after[b4]["route_id"], main["id"],
        "existing route never overwritten"
    );

    // Audit: a pending (held-back) route source plus two more unlinked buildings.
    let pending = seed_line(
        &env,
        "pending",
        "LINESTRING(0 50,100 50)",
        json!({
            "route_code": legacy_code,
            "review_reason": "parent_required;invalid_prefix",
            "parent_code": "missing",
            "ten": "Hẻm 77",
        }),
    )
    .await;
    let b5 = create_building(&env, &module, points, "b5", Value::Null).await;
    let b6 = create_building(&env, &module, points, "b6", Value::Null).await;
    let audit_path = format!("{module}/building-assignment/audit");
    let report = post_status(
        &env,
        &audit_path,
        json!({"group": "parent_missing", "limit": 100, "source_id": points.to_string()}),
        StatusCode::OK,
    )
    .await;
    assert_eq!(report["total"], 3, "{report}");
    let counted: i64 = report["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["count"].as_i64().unwrap())
        .sum();
    assert_eq!(counted, 3);
    assert_eq!(report["items"][0]["building_id"], b5.as_str());
    assert_eq!(
        report["items"][0]["pending"][0]["source_id"],
        pending.to_string()
    );
    let cluster = report["clusters"][0]["key"].clone();
    let (_, clustered) = env
        .post(
            Who::Owner,
            &audit_path,
            json!({"group": "parent_missing", "cluster": cluster, "source_id": points.to_string()}),
        )
        .await;
    assert_eq!(ids(&clustered["items"]), std::slice::from_ref(&b5));
    let (_, ready) = env
        .post(
            Who::Owner,
            &audit_path,
            json!({"group": "ready", "source_id": points.to_string()}),
        )
        .await;
    assert_eq!(ids(&ready["items"]), std::slice::from_ref(&b6));

    let preview_path = format!("{module}/building-assignment/preview");
    let scoped = post_status(
        &env,
        &preview_path,
        json!({"building_ids": [b6], "strict": true, "limit": 100}),
        StatusCode::OK,
    )
    .await;
    assert_eq!(scoped["counts"]["high"], 1, "{scoped}");
    assert_eq!(scoped["items"][0]["building_id"], b6.as_str());
    post_status(
        &env,
        &preview_path,
        json!({"building_ids": [b5, b5], "limit": 100}),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    // Already routed building -> the batch changed.
    post_status(
        &env,
        &preview_path,
        json!({"building_ids": [b1], "limit": 100}),
        StatusCode::CONFLICT,
    )
    .await;
    post_status(
        &env,
        &format!("{module}/building-assignment/apply"),
        json!({
            "building_ids": [b6], "limit": 100, "strict": true,
            "preview_token": scoped["preview_token"],
            "assignments": {b6.clone(): main["id"]},
        }),
        StatusCode::OK,
    )
    .await;
    let (_, remaining) = env
        .post(
            Who::Owner,
            &audit_path,
            json!({"source_id": points.to_string()}),
        )
        .await;
    assert_eq!(remaining["total"], 2, "{remaining}");
}
