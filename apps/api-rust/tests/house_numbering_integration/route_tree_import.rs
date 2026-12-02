//! Ports of `modules/house_numbering/tests/integration/test_route_tree_import.py`.
//! UNVERIFIED: written without execution. Route codes, names and geometry are namespaced per
//! run because the shared fixture keeps `route-tree-import:<code>` aliases for the whole project.

use std::collections::HashMap;

use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, Env, Who};

fn tag() -> String {
    Uuid::new_v4().simple().to_string()[..8].to_owned()
}

/// Per-run translation so `by_prefix` parent candidates cannot see other tests' streets.
fn offset() -> f64 {
    ((Uuid::new_v4().as_u128() % 999) as f64 + 1.0) * 10_000.0
}

fn line(o: f64, pts: &[(f64, f64)]) -> String {
    let body: Vec<String> = pts
        .iter()
        .map(|(x, y)| format!("{} {}", x + o, y + o))
        .collect();
    format!("LINESTRING({})", body.join(","))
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

/// `_seed_source` plus the Python `UPDATE ... SET attributes` step.
async fn seed(env: &Env, fid: &str, wkt: &str, attrs: Value) -> Uuid {
    let extent = json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 100, "crs_code": 3857});
    let sid = env.seed_source("LineString", fid, wkt, extent).await;
    sqlx::query("UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2")
        .bind(attrs)
        .bind(sid)
        .execute(&env.admin)
        .await
        .unwrap();
    sid
}

/// Port of test_route_tree_import.py::test_route_hierarchy_preview_apply_and_reimport
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn route_hierarchy_preview_apply_and_reimport() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let t = tag();
    let code = |c: &str| format!("{c}-{t}");
    let o = offset();

    let mut layers = Vec::new();
    for (c, name, parent, prefix, wkt) in [
        (
            "A",
            "Main Street",
            "",
            "",
            line(o, &[(0.0, 0.0), (100.0, 0.0)]),
        ),
        (
            "B",
            "Alley 155",
            "A",
            "155",
            line(o, &[(50.0, 0.0), (50.0, 80.0)]),
        ),
        (
            "C",
            "Branch 155/3",
            "B",
            "3",
            line(o, &[(50.0, 40.0), (100.0, 40.0)]),
        ),
    ] {
        let parent_code = if parent.is_empty() {
            String::new()
        } else {
            code(parent)
        };
        let sid = seed(
            &env,
            &code(c),
            &wkt,
            json!({"code": code(c), "name": format!("{name} {t}"), "parent": parent_code, "prefix": prefix}),
        )
        .await;
        layers.push(json!({
            "source_id": sid.to_string(),
            "default_type": if parent.is_empty() { "street" } else { "alley" },
            "mapping": {"code": "code", "name": "name", "parent_code": "parent", "prefix": "prefix"},
        }));
    }
    let preview_url = format!("{module}/route-import/preview");
    let apply_url = format!("{module}/route-import/apply");
    let body = json!({"layers": [layers[2].clone(), layers[1].clone(), layers[0].clone()]});

    let b_key = format!("{}:{}", layers[1]["source_id"].as_str().unwrap(), code("B"));
    let missing_parent = with(
        &body,
        json!({"overrides": {b_key: {"parent_code": "", "prefix": "155"}}}),
    );
    let (status, suggested) = env.post(Who::Owner, &preview_url, missing_parent).await;
    assert_eq!(status, StatusCode::OK, "{suggested}");
    let incomplete = items(&suggested)
        .iter()
        .find(|r| r["code"] == code("B"))
        .expect("row B");
    assert_eq!(incomplete["state"], "error");
    assert!(
        incomplete["parent_suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["code"] == code("A")),
        "{incomplete}"
    );

    let (status, plan) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert!(plan["ready"] == 3 && plan["errors"] == 0, "{plan}");
    assert_eq!(items(&plan).last().unwrap()["resolved_prefix"], "155/3");

    // Preview never writes: none of this run's routes exist yet (shared fixture, so no `[] ==`).
    let names = [
        format!("Main Street {t}"),
        format!("Alley 155 {t}"),
        format!("Branch 155/3 {t}"),
    ];
    let (_, before) = env.get(Who::Owner, &format!("{module}/routes")).await;
    assert!(items(&before)
        .iter()
        .all(|r| !names.iter().any(|n| r["name"] == n.as_str())));

    let (status, stale) = env
        .post(
            Who::Owner,
            &apply_url,
            with(&body, json!({"preview_token": "0".repeat(64)})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(stale["code"], "STALE_ROUTE_IMPORT");

    let (status, applied) = env
        .post(
            Who::Owner,
            &apply_url,
            with(&body, json!({"preview_token": plan["preview_token"]})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    assert_eq!(applied["created"], 3);

    let (_, routes) = env.get(Who::Owner, &format!("{module}/routes")).await;
    let routes: HashMap<String, &Value> = items(&routes)
        .iter()
        .map(|r| (r["name"].as_str().unwrap_or_default().to_owned(), r))
        .collect();
    let (alley, branch) = (&routes[&names[1]], &routes[&names[2]]);
    assert_eq!(branch["parent_route_id"], alley["id"]);
    assert_eq!(branch["prefix"], "155/3");

    let (status, again) = env.post(Who::Owner, &preview_url, body).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert!(again["existing"] == 3 && again["errors"] == 0, "{again}");
}
