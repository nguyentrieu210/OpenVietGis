//! Port of modules/house_numbering/tests/integration/test_cluster_correction.py.
//! UNVERIFIED: written without execution.
//!
//! DIFF: the Python test ran on a fresh database. The Rust fixture is shared, so the four
//! buildings live in ONE Point source (extra features inserted via the admin pool), the audit
//! is scoped with `source_id`, road names carry a random tag, and DB assertions are restricted
//! to the buildings created here instead of whole-organization counts.

use crate::support::{self, Env, Who};
use http::StatusCode;
use ovg_module_house_numbering::assignment::cluster_key;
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

async fn create_route(env: &Env, module: &str, name: &str, source: Uuid, fid: &str) -> Value {
    set_attrs(env, source, fid, &json!({})).await;
    post_status(
        env,
        &format!("{module}/routes"),
        json!({
            "name": name,
            "route_type": "street",
            "parent_route_id": null,
            "prefix": null,
            "source_id": source.to_string(),
            "feature_id": fid,
            "direction_state": "forward",
            "source_label": "HN019 edge fixture",
            "status": "confirmed",
        }),
        StatusCode::CREATED,
    )
    .await
}

/// Port of test_cluster_correction.py::test_cluster_correction_protects_distance_source_and_stale_preview
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn cluster_correction_protects_distance_source_and_stale_preview() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let tag = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let right_name = format!("Đường Đúng {tag}");

    let old_source = env
        .seed_source("LineString", "old", "LINESTRING(0 100,100 100)", extent())
        .await;
    let old = create_route(
        &env,
        &module,
        &format!("Đường Sai {tag}"),
        old_source,
        "old",
    )
    .await;
    let new_source = env
        .seed_source("LineString", "new", "LINESTRING(0 0,100 0)", extent())
        .await;
    let new = create_route(&env, &module, &right_name, new_source, "new").await;
    let old_id = old["id"].as_str().unwrap().to_owned();
    let attrs = json!({"ten_duong": right_name, "hem": "", "tuyen_id": old_id});

    let mut points = None;
    let mut ids = Vec::new();
    for (fid, y, eligibility) in [
        ("near1", 3, "eligible"),
        ("near2", 8, "eligible"),
        ("far", 100, "eligible"),
        ("ineligible", 4, "ineligible"),
    ] {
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
        let mut body = json!({
            "source_id": source.to_string(),
            "feature_id": fid,
            "eligibility": eligibility,
        });
        if eligibility == "ineligible" {
            body["ineligibility_reason"] = json!("fixture");
        }
        let created = post_status(
            &env,
            &format!("{module}/buildings"),
            body,
            StatusCode::CREATED,
        )
        .await;
        ids.push(created["id"].as_str().unwrap().to_owned());
    }
    let points = points.unwrap();

    let group = cluster_key(&right_name, "", &old_id);
    let audit = post_status(
        &env,
        &format!("{module}/building-assignment/audit"),
        json!({
            "group": "address_conflict",
            "cluster": group,
            "limit": 100,
            "source_id": points.to_string(),
        }),
        StatusCode::OK,
    )
    .await;
    assert_eq!(audit["active_cluster"]["count"], 4, "{audit}");

    let body = json!({"cluster": group, "building_ids": ids, "max_distance_m": 35});
    let endpoint = format!("{module}/building-assignment/correction");
    let with = |extra: Value| {
        let mut merged = body.clone();
        for (key, value) in extra.as_object().unwrap() {
            merged[key] = value.clone();
        }
        merged
    };
    let plan = post_status(
        &env,
        &format!("{endpoint}/preview"),
        body.clone(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(plan["recommended_route_id"], new["id"], "{plan}");
    assert_eq!(plan["candidates"][0]["within_limit"], 2, "{plan}");
    assert_eq!(plan["original_routes"][0]["route_id"], old["id"], "{plan}");
    post_status(
        &env,
        &format!("{endpoint}/preview"),
        with(json!({"cluster": "0".repeat(24)})),
        StatusCode::CONFLICT,
    )
    .await;
    post_status(
        &env,
        &format!("{endpoint}/preview"),
        with(json!({"max_distance_m": 80})),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    let payload = with(json!({
        "route_id": new["id"],
        "selected_ids": &ids[..2],
        "reason": "Đã kiểm tra đúng đường thực tế",
        "preview_token": plan["preview_token"],
    }));
    let apply = format!("{endpoint}/apply");
    let override_with = |extra: Value| {
        let mut merged = payload.clone();
        for (key, value) in extra.as_object().unwrap() {
            merged[key] = value.clone();
        }
        merged
    };
    // Wrong target route, out-of-range building, ineligible building: all refused.
    post_status(
        &env,
        &apply,
        override_with(json!({"route_id": old["id"]})),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    post_status(
        &env,
        &apply,
        override_with(json!({"selected_ids": [ids[2]]})),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    post_status(
        &env,
        &apply,
        override_with(json!({"selected_ids": [ids[3]]})),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    post_status(
        &env,
        &apply,
        override_with(json!({"preview_token": "0".repeat(64)})),
        StatusCode::CONFLICT,
    )
    .await;
    let result = post_status(&env, &apply, payload.clone(), StatusCode::OK).await;
    assert_eq!(result["assigned"], 2, "{result}");
    // Replaying the same payload is stale: the buildings are no longer unlinked.
    post_status(&env, &apply, payload, StatusCode::CONFLICT).await;
    let (status, remaining) = env
        .post(
            Who::Owner,
            &format!("{module}/building-assignment/audit"),
            json!({"group": "address_conflict", "cluster": group, "source_id": points.to_string()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{remaining}");
    assert_eq!(remaining["active_cluster"]["count"], 2, "{remaining}");

    // Survey evidence is immutable and every correction is audited.
    let survey_codes: Vec<String> = sqlx::query_scalar(
        "SELECT attributes->>'tuyen_id' FROM spatial.reference_features WHERE source_id=$1",
    )
    .bind(points)
    .fetch_all(&env.admin)
    .await
    .unwrap();
    assert_eq!(survey_codes.len(), 4);
    assert!(survey_codes.iter().all(|code| *code == old_id));
    let uuids: Vec<Uuid> = ids.iter().map(|id| id.parse().unwrap()).collect();
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events WHERE organization_id=$1 AND resource_id = ANY($2)
           AND action='house_numbering.building.correct_route_code'",
    )
    .bind(env.org)
    .bind(&uuids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(audited, 2);
}
