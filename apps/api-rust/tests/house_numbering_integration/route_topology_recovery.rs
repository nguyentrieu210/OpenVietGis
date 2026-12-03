//! Port of modules/house_numbering/tests/integration/test_route_topology_recovery.py.
//! UNVERIFIED: written without execution.
//!
//! DIFF: the Python test ran on a fresh database. The Rust fixture is shared, so every route
//! code, feature id and road name carries a random tag (route codes, `existing_paths` and
//! recovery group ids are project-wide), and the saved-route assertions are restricted to the
//! routes linked to the sources created here instead of counting the whole project.

use crate::support::{self, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

fn extent() -> Value {
    json!({"min_x": 0, "min_y": 0, "max_x": 300, "max_y": 300, "crs_code": 3857})
}

/// Port of the Python `seed` helper: one LineString source holding one feature, with the
/// route-import attributes written through the admin pool. Returns the layer body.
#[allow(clippy::too_many_arguments)]
async fn seed(
    env: &Env,
    code: &str,
    name: &str,
    kind: &str,
    parent: &str,
    prefix: &str,
    wkt: &str,
    review: bool,
) -> (Uuid, Value) {
    let source = env.seed_source("LineString", code, wkt, extent()).await;
    let mut attrs =
        json!({"code": code, "name": name, "kind": kind, "parent": parent, "prefix": prefix});
    if review {
        attrs["review_reason"] = json!("legacy");
    }
    sqlx::query("UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2")
        .bind(&attrs)
        .bind(source)
        .execute(&env.admin)
        .await
        .unwrap();
    let layer = json!({
        "source_id": source.to_string(),
        "mapping": {
            "code": "code",
            "name": "name",
            "route_type": "kind",
            "parent_code": "parent",
            "prefix": "prefix",
        },
    });
    (source, layer)
}

/// `{**base, **extra}` for JSON objects.
fn merged(base: &Value, extra: Value) -> Value {
    let mut out = base.clone();
    for (key, value) in extra.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

async fn post_status(env: &Env, path: &str, body: &Value, want: StatusCode) -> Value {
    let (status, value) = env.post(Who::Owner, path, body.clone()).await;
    assert_eq!(status, want, "{path}: {value}");
    value
}

fn find<'a>(items: &'a Value, key: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|r| {
            r.get(key)
                .is_some_and(|v| !v.is_null() && v != &json!(false) && v != &json!([]))
        })
        .unwrap_or_else(|| panic!("no item with `{key}`: {items}"))
}

/// Port of test_route_topology_recovery.py::test_recovery_groups_and_missing_parent_using_existing_gis_geometry
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn recovery_groups_and_missing_parent_using_existing_gis_geometry() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let tag = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let road = format!("Đường A {tag}");
    let alley = format!("{road} hẻm");
    let (code_r, code_a, code_b) = (format!("R{tag}"), format!("A{tag}"), format!("B{tag}"));
    let (code_d1, code_d2) = (format!("D1{tag}"), format!("D2{tag}"));
    let (code_p, code_f) = (format!("P{tag}"), format!("F{tag}"));

    let (root_src, root) = seed(
        &env,
        &code_r,
        &road,
        "street",
        "",
        "",
        "LINESTRING(0 0,100 0)",
        false,
    )
    .await;
    let (a_src, a) = seed(
        &env,
        &code_a,
        &format!("{alley} 12/3"),
        "alley",
        "",
        "12/3",
        "LINESTRING(30 30,60 30)",
        true,
    )
    .await;
    let (b_src, b) = seed(
        &env,
        &code_b,
        &format!("{alley} 12/3"),
        "street",
        "",
        "12/3",
        "LINESTRING(60 30,90 30)",
        true,
    )
    .await;
    let (_, bad1) = seed(
        &env,
        &code_d1,
        &format!("{alley} 99"),
        "alley",
        &code_r,
        "99",
        "LINESTRING(5 0,5 10)",
        true,
    )
    .await;
    let (_, bad2) = seed(
        &env,
        &code_d2,
        &format!("{alley} 99"),
        "alley",
        &code_r,
        "99",
        "LINESTRING(100 100,120 120)",
        true,
    )
    .await;
    let (parent_src, _) = seed(
        &env,
        &code_p,
        "Other",
        "street",
        "",
        "",
        "LINESTRING(30 0,30 30)",
        false,
    )
    .await;
    let (far_src, _) = seed(
        &env,
        &code_f,
        "Other",
        "street",
        "",
        "",
        "LINESTRING(250 250,260 260)",
        false,
    )
    .await;
    let body = json!({"layers": [root, a, b, bad1, bad2]});
    let preview_path = format!("{module}/route-import/preview");

    let p = post_status(&env, &preview_path, &body, StatusCode::OK).await;
    let option = |prefix: &str| -> Value {
        p["merge_options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["prefix"] == prefix)
            .unwrap_or_else(|| panic!("no merge option {prefix}: {p}"))
            .clone()
    };
    assert_eq!(option("12/3")["status"], "connected", "{p}");
    assert_eq!(option("99")["status"], "disconnected", "{p}");
    assert_eq!(p["missing_parents"].as_array().unwrap().len(), 1, "{p}");
    let missing = p["missing_parents"][0].clone();
    assert_eq!(missing["prefix"], "12", "{p}");
    assert_eq!(missing["children"], 2, "{p}");

    // A disconnected group cannot be merged.
    post_status(
        &env,
        &preview_path,
        &merged(&body, json!({"merge_groups": [option("99")["id"]]})),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    let parent_feature = json!({
        "task_id": missing["id"],
        "source_id": parent_src.to_string(),
        "feature_id": code_p,
    });
    let merge_body = merged(
        &body,
        json!({"merge_groups": [option("12/3")["id"]], "parent_features": [parent_feature]}),
    );
    // A manual parent whose geometry touches no child is flagged.
    let far_body = merged(
        &merge_body,
        json!({"parent_features": [merged(
            &parent_feature,
            json!({"source_id": far_src.to_string(), "feature_id": code_f}),
        )]}),
    );
    let bad = post_status(&env, &preview_path, &far_body, StatusCode::OK).await;
    let bad_parent = find(&bad["items"], "manual_parent");
    assert!(
        bad_parent["errors"]
            .as_array()
            .unwrap()
            .contains(&json!("review_parent_has_no_connected_child")),
        "{bad}"
    );

    let grouped = post_status(&env, &preview_path, &merge_body, StatusCode::OK).await;
    let merged_row = find(&grouped["items"], "segments");
    let manual = find(&grouped["items"], "manual_parent");
    assert_eq!(
        merged_row["segments"].as_array().unwrap().len(),
        2,
        "{grouped}"
    );
    assert_eq!(merged_row["route_type"], "alley");
    assert_eq!(manual["manual_parent_child_count"], 1, "{grouped}");
    assert_eq!(grouped["missing_parents"], json!([]));

    let overrides = json!({
        manual["key"].as_str().unwrap(): {"parent_code": code_r, "prefix": "12", "reviewed": true},
        merged_row["key"].as_str().unwrap(): {
            "parent_code": manual["code"],
            "prefix": "12/3",
            "reviewed": true,
        },
    });
    let confirmed = merged(&merge_body, json!({"overrides": overrides}));
    let plan = post_status(&env, &preview_path, &confirmed, StatusCode::OK).await;
    assert_eq!(plan["ready"], 3, "{plan}");
    let selected: Vec<Value> = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["state"] == "ready")
        .map(|r| r["key"].clone())
        .collect();
    let result = post_status(
        &env,
        &format!("{module}/route-import/apply"),
        &merged(
            &confirmed,
            json!({"selected_keys": selected, "preview_token": plan["preview_token"]}),
        ),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(result["created"], 3, "{result}");

    // Only the routes linked to this test's sources (the shared project holds others).
    let mine: Vec<String> = [root_src, a_src, b_src, parent_src]
        .iter()
        .map(Uuid::to_string)
        .collect();
    let (status, listed) = env.get(Who::Owner, &format!("{module}/routes")).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let actual: Vec<&Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r["linked_source_id"]
                .as_str()
                .is_some_and(|source| mine.iter().any(|m| m == source))
        })
        .collect();
    assert_eq!(actual.len(), 3, "{listed}");
    let child = actual.iter().find(|r| r["prefix"] == "12/3").unwrap();
    let saved_parent = actual.iter().find(|r| r["prefix"] == "12").unwrap();
    assert_eq!(child["parent_route_id"], saved_parent["id"]);
    assert_eq!(child["segments"].as_array().unwrap().len(), 2);

    // Reopening the source without a merge request must restore the saved group.
    let again = post_status(&env, &preview_path, &body, StatusCode::OK).await;
    assert_eq!(again["existing"], 2, "{again}");
    assert_eq!(
        again["missing_parents"].as_array().unwrap().len(),
        0,
        "{again}"
    );
    let replay = post_status(&env, &preview_path, &confirmed, StatusCode::OK).await;
    assert_eq!(replay["existing"], 3, "{replay}");
}
