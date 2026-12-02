//! Port of modules/house_numbering/tests/integration/test_catalog_recovery.py.
//! UNVERIFIED: written without execution.
//!
//! DIFF: the Python test ran on a fresh database. The Rust fixture is shared, so the five
//! observed buildings live in ONE Point source (extra features inserted via the admin pool),
//! catalog preview/apply are scoped with `source_id`, road names carry a random tag, and DB
//! assertions are restricted to the rows created here instead of whole-organization counts.

use crate::support::{self, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

fn extent() -> Value {
    json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 150, "crs_code": 3857})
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

async fn post_status(env: &Env, path: &str, body: Value, want: StatusCode) -> Value {
    let (status, value) = env.post(Who::Owner, path, body).await;
    assert_eq!(status, want, "{path}: {value}");
    value
}

/// Port of test_catalog_recovery.py::test_catalog_reviewed_alias_is_code_scoped_and_stale_safe
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn catalog_reviewed_alias_is_code_scoped_and_stale_safe() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let tag = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let route_name = format!("Đường số 9 {tag}");
    let road = format!("Đường số 9 {tag} Ấp 21");

    let old_source = env
        .seed_source("LineString", "old", "LINESTRING(0 0,100 0)", extent())
        .await;
    set_attrs(&env, old_source, "old", &json!({"ten": route_name})).await;
    let old = post_status(
        &env,
        &format!("{module}/routes"),
        json!({
            "name": route_name,
            "route_type": "street",
            "parent_route_id": null,
            "prefix": null,
            "source_id": old_source.to_string(),
            "feature_id": "old",
            "direction_state": "forward",
            "source_label": "HN019 edge fixture",
            "status": "confirmed",
        }),
        StatusCode::CREATED,
    )
    .await;
    let old_id = old["id"].as_str().unwrap().to_owned();

    let cases = [
        ("a", 3, "", old_id.as_str()),
        ("b", 8, "", old_id.as_str()),
        ("far", 100, "", old_id.as_str()),
        ("wrong_prefix", 4, "77", old_id.as_str()),
        ("nocode", 5, "", ""),
    ];
    let mut points = None;
    let mut ids = Vec::new();
    for (fid, y, alley, code) in cases {
        let attrs = json!({"ten_duong": road, "hem": alley, "tuyen_id": code});
        let wkt = format!("POINT(20 {y})");
        let source = match points {
            None => {
                let source = env.seed_source("Point", fid, &wkt, extent()).await;
                set_attrs(&env, source, fid, &attrs).await;
                points = Some(source);
                source
            }
            Some(source) => {
                add_feature(&env, source, fid, &wkt, &attrs).await;
                source
            }
        };
        let created = post_status(
            &env,
            &format!("{module}/buildings"),
            json!({"source_id": source.to_string(), "feature_id": fid, "eligibility": "eligible"}),
            StatusCode::CREATED,
        )
        .await;
        ids.push(created["id"].as_str().unwrap().to_owned());
    }
    let points = points.unwrap();
    let pending = env
        .seed_source("LineString", "pending", "LINESTRING(20 0,20 50)", extent())
        .await;
    set_attrs(
        &env,
        pending,
        "pending",
        &json!({
            "ten": format!("Đường số 9 {tag} Ấp 21 hẻm 77"),
            "prefix": "77",
            "route_type": "alley",
            "route_code": format!("legacy_77_{tag}"),
            "review_reason": "parent_required",
        }),
    )
    .await;

    let ep = format!("{module}/building-assignment/catalog-recovery");
    let scope = json!({"source_id": points.to_string()});
    let report = post_status(
        &env,
        &format!("{ep}/preview"),
        scope.clone(),
        StatusCode::OK,
    )
    .await;
    let counts = &report["counts"];
    assert_eq!(counts["total"], 4, "{report}");
    assert_eq!(counts["prefix_mismatch"], 1, "{report}");
    assert_eq!(counts["same_prefix"], 3, "{report}");
    assert_eq!(counts["near"], 2, "{report}");
    assert_eq!(counts["source_path_houses"], 1, "{report}");
    assert_eq!(report["items"].as_array().unwrap().len(), 1, "{report}");
    let row = &report["items"][0];
    assert_eq!(row["reviewable"], true);
    assert_eq!(row["near"], 2);
    assert_eq!(row["count"], 3);

    let row_id = row["id"].as_str().unwrap().to_owned();
    let reason = "Đã xác minh tên đường tại Ấp 21";
    let payload = json!({
        "source_id": points.to_string(),
        "selections": {row_id.clone(): row["token"]},
        "reason": reason,
    });
    // A forged token is stale.
    post_status(
        &env,
        &format!("{ep}/apply"),
        json!({
            "source_id": points.to_string(),
            "selections": {row_id.clone(): "0".repeat(64)},
            "reason": reason,
        }),
        StatusCode::CONFLICT,
    )
    .await;
    let applied = post_status(
        &env,
        &format!("{ep}/apply"),
        payload.clone(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        applied,
        json!({"aliases": 1, "routes": 1, "potential_houses": 2})
    );
    // The reviewed alias removes the group, so replaying the same selection is stale.
    post_status(&env, &format!("{ep}/apply"), payload, StatusCode::CONFLICT).await;

    let result = post_status(
        &env,
        &format!("{module}/building-assignment/preview"),
        json!({"building_ids": ids, "strict": true, "limit": 100}),
        StatusCode::OK,
    )
    .await;
    let mut high: Vec<String> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["confidence"] == "high")
        .map(|x| x["building_id"].as_str().unwrap().to_owned())
        .collect();
    high.sort();
    let mut expected = ids[..2].to_vec();
    expected.sort();
    assert_eq!(high, expected, "{result}");

    // Official route / building / survey data stay untouched; the audit trail is written once.
    let old_uuid: Uuid = old_id.parse().unwrap();
    let (name, aliases): (String, i32) = sqlx::query_as(
        "SELECT name, jsonb_array_length(reviewed_aliases) FROM house_numbering.routes WHERE id=$1",
    )
    .bind(old_uuid)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(name, route_name);
    assert_eq!(aliases, 1);
    let uuids: Vec<Uuid> = ids.iter().map(|id| id.parse().unwrap()).collect();
    let routed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.buildings WHERE id = ANY($1) AND route_id IS NOT NULL",
    )
    .bind(&uuids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(routed, 0);
    let survey_road: String = sqlx::query_scalar(
        "SELECT attributes->>'ten_duong' FROM spatial.reference_features WHERE source_id=$1 AND feature_id='a'",
    )
    .bind(points)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(survey_road, road);
    let audit_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events WHERE organization_id=$1 AND resource_id=$2
           AND action='house_numbering.route.review_address_alias'",
    )
    .bind(env.org)
    .bind(old_uuid)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(audit_events, 1);
}
