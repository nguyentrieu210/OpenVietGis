//! Port of modules/house_numbering/tests/integration/test_prefix_recovery.py.
//! UNVERIFIED: written without execution.
//!
//! DIFF: the Python test ran on a fresh database. The Rust fixture is shared, so the six
//! observed buildings live in ONE Point source (extra features inserted via the admin pool),
//! the preview is scoped with `source_id`, road names / pending route codes carry a random
//! tag, and DB assertions are restricted to the rows created here.

use crate::support::{self, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn extent() -> Value {
    json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 300, "crs_code": 3857})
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

async fn create_route(
    env: &Env,
    module: &str,
    name: &str,
    source: Uuid,
    fid: &str,
    parent: Option<&Value>,
    prefix: Option<&str>,
) -> Value {
    post_status(
        env,
        &format!("{module}/routes"),
        json!({
            "name": name,
            "route_type": if parent.is_some() { "alley" } else { "street" },
            "parent_route_id": parent.map(|p| p["id"].clone()),
            "prefix": prefix,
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

/// Port of test_prefix_recovery.py::test_prefix_recovery
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn prefix_recovery() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let tag = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let road = format!("Đường A {tag}");

    let root_source = seed_line(&env, "root", "LINESTRING(0 0,100 0)", json!({"ten": road})).await;
    let root = create_route(&env, &module, &road, root_source, "root", None, None).await;
    let other_source = seed_line(
        &env,
        "other",
        "LINESTRING(0 200,100 200)",
        json!({"ten": road}),
    )
    .await;
    create_route(&env, &module, &road, other_source, "other", None, None).await;
    let parent_name = format!("{road} hẻm 12");
    let parent_source = seed_line(
        &env,
        "parent",
        "LINESTRING(20 0,20 50)",
        json!({"ten": parent_name}),
    )
    .await;
    let parent = create_route(
        &env,
        &module,
        &parent_name,
        parent_source,
        "parent",
        Some(&root),
        Some("12"),
    )
    .await;

    let root_id = root["id"].as_str().unwrap().to_owned();
    let mut points = None;
    let mut building_ids: Vec<Uuid> = Vec::new();
    for (fid, geom, branch) in [
        ("a", "POINT(22 35)", "12/3"),
        ("b", "POINT(95 150)", "12/3"),
        ("c", "POINT(50 50)", "12/8/9"),
        ("d", "POINT(20 2)", "???"),
        ("e", "POINT(35 38)", "12/4"),
        ("f", "POINT(20 3)", "12/99"),
    ] {
        let attrs = json!({"ten_duong": road, "hem": branch, "tuyen_id": root_id});
        let source = match points {
            None => {
                let source = env.seed_source("Point", fid, geom, extent()).await;
                set_attrs(&env, source, fid, &attrs).await;
                points = Some(source);
                source
            }
            Some(source) => {
                add_feature(&env, source, fid, geom, &attrs).await;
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
        building_ids.push(created["id"].as_str().unwrap().parse().unwrap());
    }
    let points = points.unwrap();
    for (fid, geom, branch) in [
        ("seg1", "LINESTRING(20 35,30 35)", "12/3"),
        ("seg2", "LINESTRING(30 35,40 35)", "12/3"),
        ("gap", "LINESTRING(50 50,70 50)", "12/8/9"),
        ("branch_a", "LINESTRING(20 40,30 40)", "12/4"),
        ("branch_b", "LINESTRING(50 45,60 45)", "12/4"),
    ] {
        seed_line(
            &env,
            fid,
            geom,
            json!({
                "ten": format!("{road} hẻm {branch}"),
                "prefix": branch,
                "route_type": "alley",
                "route_code": format!("{fid}_{tag}"),
                "review_reason": "parent_required",
            }),
        )
        .await;
    }

    let ep = format!("{module}/building-assignment/prefix-recovery/preview");
    let report = post_status(
        &env,
        &ep,
        json!({"source_id": points.to_string()}),
        StatusCode::OK,
    )
    .await;
    assert_eq!(report["counts"]["total"], 5, "{report}");
    let by_path: HashMap<String, &Value> = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["alley"].as_str().unwrap().to_owned(), x))
        .collect();
    assert_eq!(by_path["12/3"]["status"], "connected_review", "{report}");
    assert_eq!(by_path["12/3"]["near"], 1, "{report}");
    assert_eq!(
        by_path["12/3"]["parent_candidates"][0]["route_id"],
        parent["id"]
    );
    // The two same-named roots both occupy the empty prefix at chain level 0.
    assert_eq!(by_path["12/3"]["chain"][0]["existing_count"], 2, "{report}");
    assert_eq!(by_path["12/8/9"]["status"], "parent_missing");
    assert_eq!(by_path["12/4"]["status"], "ambiguous_geometry");
    assert_eq!(by_path["12/99"]["status"], "missing_geometry");

    let result = post_status(
        &env,
        &ep,
        json!({"source_id": points.to_string(), "search": "12/3", "limit": 1}),
        StatusCode::OK,
    )
    .await;
    assert_eq!(result["filtered_groups"], 1, "{result}");
    assert_eq!(result["items"][0]["alley"], "12/3");

    // A preview never mutates the registry.
    let routes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.routes WHERE organization_id=$1 AND project_id=$2 AND name LIKE $3",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(format!("%{tag}%"))
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(routes, 3);
    let routed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.buildings WHERE id = ANY($1) AND route_id IS NOT NULL",
    )
    .bind(&building_ids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(routed, 0);
}
