//! Ports of `modules/house_numbering/tests/integration/test_route_segments.py`.
//! UNVERIFIED: written without execution. Codes and road names carry a per-run tag because the
//! shared fixture keeps `route-tree-import:<code>` aliases and address matching project-wide.

use std::collections::HashMap;

use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, Env, Who};

fn tag() -> String {
    Uuid::new_v4().simple().to_string()[..8].to_owned()
}

fn items(value: &Value) -> &Vec<Value> {
    value["items"].as_array().expect("items array")
}

/// `{**base, **extra}` for JSON objects.
fn with(base: &Value, extra: Value) -> Value {
    let mut out = base.clone();
    for (key, value) in extra.as_object().expect("object") {
        out[key] = value.clone();
    }
    out
}

fn extent() -> Value {
    json!({"min_x": 0, "min_y": 0, "max_x": 300, "max_y": 100, "crs_code": 3857})
}

/// Python `seed(fid, wkt, attrs, family)`.
async fn seed(env: &Env, fid: &str, wkt: &str, attrs: Value, family: &str) -> Uuid {
    let sid = env.seed_source(family, fid, wkt, extent()).await;
    sqlx::query("UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2")
        .bind(attrs)
        .bind(sid)
        .execute(&env.admin)
        .await
        .unwrap();
    sid
}

/// Python `layer(code, logical, name, parent, prefix, wkt)`.
async fn layer(
    env: &Env,
    (code, logical, name, parent, prefix, wkt): (&str, &str, &str, &str, &str, &str),
) -> Value {
    let attrs =
        json!({"code": code, "logical": logical, "name": name, "parent": parent, "prefix": prefix});
    let sid = seed(env, code, wkt, attrs, "LineString").await;
    json!({
        "source_id": sid.to_string(),
        "default_type": if parent.is_empty() { "street" } else { "alley" },
        "mapping": {
            "code": "code", "logical_code": "logical", "name": "name",
            "parent_code": "parent", "prefix": "prefix",
        },
    })
}

/// The Python outsider source lives in another world; here it lives in a sibling project.
async fn foreign_source(env: &Env, project: Uuid, fid: &str, wkt: &str) -> Uuid {
    let source = Uuid::new_v4();
    let (content, schema, manifest) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    sqlx::query(
        "INSERT INTO spatial.data_sources (
            id, organization_id, project_id, name, kind, reference_key, fixture_version,
            manifest_digest, source_asset_id, lifecycle, validation_state, validation_reason,
            source_crs, stored_crs, schema_state, geometry_family, dimensions,
            feature_count_state, feature_count, extent_state, extent,
            catalog_revision, content_revision, schema_revision, created_at, updated_at, retired_at
         ) VALUES ($1,$2,$3,'HN test foreign','reference_fixture',$4,'hn-test-v1',$5,NULL,'active','ready',NULL,
            3857,3857,'known','LineString','XY','known',1,'available',$6,1,$7,$8,now(),now(),NULL)",
    )
    .bind(source)
    .bind(env.org)
    .bind(project)
    .bind(format!("hn_ref_{}", source.simple()))
    .bind(&manifest)
    .bind(json!({"min_x": 300, "min_y": 0, "max_x": 400, "max_y": 0, "crs_code": 3857}))
    .bind(&content)
    .bind(&schema)
    .execute(&env.admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO spatial.reference_features (
            organization_id,project_id,source_id,feature_id,attributes,geometry,
            geometry_state,content_revision,schema_revision
         ) VALUES ($1,$2,$3,$4,'{}'::jsonb,ST_GeomFromText($5,3857),'present',$6,$7)",
    )
    .bind(env.org)
    .bind(project)
    .bind(source)
    .bind(fid)
    .bind(wkt)
    .bind(&content)
    .bind(&schema)
    .execute(&env.admin)
    .await
    .unwrap();
    source
}

/// Port of test_route_segments.py::test_grouped_segments_alpha_hierarchy_and_alias
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn grouped_segments_alpha_hierarchy_and_alias() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let t = tag();
    let c = |code: &str| format!("{code}-{t}");
    let main_logical = c("MAIN");
    let (road, alley_name, child_name) = (
        format!("Đường A {t}"),
        format!("Hẻm C19 {t}"),
        format!("Hẻm C19/30A {t}"),
    );

    let main_a = layer(
        &env,
        (
            &c("M1"),
            &main_logical,
            &road,
            "",
            "",
            "LINESTRING(0 0,100 0)",
        ),
    )
    .await;
    let main_b = layer(
        &env,
        (
            &c("M2"),
            &main_logical,
            &road,
            "",
            "",
            "LINESTRING(200 0,100 0)",
        ),
    )
    .await;
    let alley = layer(
        &env,
        (
            &c("A1"),
            "",
            &alley_name,
            &c("M2"),
            "c19",
            "LINESTRING(150 0,150 40)",
        ),
    )
    .await;
    let child = layer(
        &env,
        (
            &c("A2"),
            "",
            &child_name,
            &c("A1"),
            "30a",
            "LINESTRING(150 40,200 40)",
        ),
    )
    .await;
    let body = json!({"layers": [main_a.clone(), main_b.clone(), alley, child]});
    let preview_url = format!("{module}/route-import/preview");

    // A third segment that does not touch the line is rejected, not silently grouped.
    let bad = layer(
        &env,
        (
            &c("M3"),
            &main_logical,
            &road,
            "",
            "",
            "LINESTRING(250 0,300 0)",
        ),
    )
    .await;
    let (status, invalid) = env
        .post(
            Who::Owner,
            &preview_url,
            json!({"layers": [main_a.clone(), main_b.clone(), bad]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{invalid}");
    assert_eq!(invalid["errors"], 1, "{invalid}");
    assert!(items(&invalid)[0]["errors"]
        .as_array()
        .unwrap()
        .contains(&json!("invalid_route_segments")));
    // A segment branching off the line is rejected too.
    let branch = layer(
        &env,
        (
            &c("M4"),
            &main_logical,
            &road,
            "",
            "",
            "LINESTRING(100 0,100 20)",
        ),
    )
    .await;
    let (status, invalid_branch) = env
        .post(
            Who::Owner,
            &preview_url,
            json!({"layers": [main_a.clone(), main_b.clone(), branch]}),
        )
        .await;
    assert!(
        status == StatusCode::OK && invalid_branch["errors"] == 1,
        "{invalid_branch}"
    );

    let (status, p) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert!(p["ready"] == 3 && p["errors"] == 0, "{p}");
    let (status, got) = env
        .post(
            Who::Owner,
            &format!("{module}/route-import/apply"),
            with(&body, json!({"preview_token": p["preview_token"]})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{got}");

    let (_, routes) = env.get(Who::Owner, &format!("{module}/routes")).await;
    let routes: HashMap<String, &Value> = items(&routes)
        .iter()
        .map(|r| (r["name"].as_str().unwrap_or_default().to_owned(), r))
        .collect();
    let main = routes[&road];
    let main_id = main["id"].as_str().unwrap().to_owned();
    let child_route = routes[&child_name];
    assert_eq!(main["segments"].as_array().unwrap().len(), 2);
    assert_eq!(routes[&alley_name]["parent_route_id"], main_id.as_str());
    assert_eq!(child_route["prefix"], "C19/30A");
    let (status, again) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert!(
        status == StatusCode::OK && again["existing"] == 3,
        "{again}"
    );

    let (status, rule) = env
        .post(
            Who::Owner,
            &format!("{module}/rules"),
            json!({"version": support::unique("seg-test"), "status": "draft", "max_distance_m": 50}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{rule}");
    let rule_id = rule["id"].as_str().unwrap().to_owned();
    let (status, ins) = env
        .post(
            Who::Owner,
            &format!("{module}/inspect"),
            json!({"x": 170, "y": -5, "crs_code": 3857, "route_id": main_id, "rule_id": rule_id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ins}");
    assert!(
        (ins["location"]["measure_m"].as_f64().unwrap() - 170.0).abs() < 1.0,
        "{ins}"
    );
    assert_eq!(ins["location"]["side"], "right");
    let (status, ins_alley) = env
        .post(
            Who::Owner,
            &format!("{module}/inspect"),
            json!({"x": 170, "y": 35, "crs_code": 3857, "route_id": child_route["id"], "rule_id": rule_id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ins_alley}");
    assert_eq!(ins_alley["suggestion"]["number"], "C19/30A/2");

    let pt = seed(
        &env,
        "B",
        "POINT(170 -5)",
        json!({"ten_duong": road, "hem": "", "tuyen_id": c("M2")}),
        "Point",
    )
    .await;
    let (status, b) = env
        .post(
            Who::Owner,
            &format!("{module}/buildings"),
            json!({"source_id": pt.to_string(), "feature_id": "B"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{b}");
    let building_id = b["id"].as_str().unwrap().to_owned();
    // The shared project holds other buildings: scope the assignment to this one
    // (Python assigned the project's first item).
    let scope = json!({"limit": 100, "source_id": pt.to_string(), "building_ids": [building_id]});
    let (status, pa) = env
        .post(
            Who::Owner,
            &format!("{module}/building-assignment/preview"),
            scope.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{pa}");
    assert_eq!(items(&pa)[0]["suggested_route_id"], main_id.as_str());
    assert_eq!(items(&pa)[0]["confidence"], "high");
    let (status, applied) = env
        .post(
            Who::Owner,
            &format!("{module}/building-assignment/apply"),
            with(
                &scope,
                json!({"preview_token": pa["preview_token"], "assignments": {building_id.clone(): main_id}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{applied}");

    let (status, pv) = env
        .post(
            Who::Owner,
            &format!("{module}/previews"),
            json!({"building_ids": [building_id], "rule_id": rule_id, "operation_id": Uuid::new_v4().to_string()}),
        )
        .await;
    assert!(
        status == StatusCode::CREATED
            && pv["candidate_changes"]
                .as_array()
                .is_some_and(|c| !c.is_empty()),
        "{pv}"
    );

    // A segment source revision changes after the preview: apply must refuse (409).
    let main_b_source = main_b["source_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let revision = "e".repeat(64);
    let mut tx = env.admin.begin().await.unwrap();
    sqlx::query(
        "UPDATE spatial.data_sources SET content_revision=$1
         WHERE id=$2 AND organization_id=$3 AND project_id=$4",
    )
    .bind(&revision)
    .bind(main_b_source)
    .bind(env.org)
    .bind(env.project)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE spatial.reference_features SET content_revision=$1
         WHERE source_id=$2 AND organization_id=$3 AND project_id=$4",
    )
    .bind(&revision)
    .bind(main_b_source)
    .bind(env.org)
    .bind(env.project)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let (status, stale) = env
        .post(
            Who::Owner,
            &format!("{module}/previews/{}/apply", pv["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");

    // Source geometry outside the project is not readable by the route creator.
    let workspace: Option<Uuid> = sqlx::query_scalar(
        "SELECT workspace_id FROM workspace.projects WHERE organization_id=$1 AND id=$2",
    )
    .bind(env.org)
    .bind(env.project)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    let mut sibling = json!({"name": "HN sibling", "slug": support::unique("hn-sibling")});
    if let Some(workspace) = workspace {
        sibling["workspace_id"] = json!(workspace.to_string());
    }
    let (status, other) = env
        .post(Who::Owner, &format!("{}/projects", env.org_path()), sibling)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{other}");
    let other_project: Uuid = other["id"].as_str().unwrap().parse().unwrap();
    let outsider = foreign_source(&env, other_project, "O", "LINESTRING(300 0,400 0)").await;
    let fresh = seed(
        &env,
        "N",
        "LINESTRING(200 0,300 0)",
        json!({}),
        "LineString",
    )
    .await;
    let (status, bad_create) = env
        .post(
            Who::Owner,
            &format!("{module}/routes"),
            json!({
                "name": "Cross project",
                "source_id": fresh.to_string(),
                "feature_id": "N",
                "segments": [
                    {"source_id": fresh.to_string(), "feature_id": "N"},
                    {"source_id": outsider.to_string(), "feature_id": "O"},
                ],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad_create}");
}
