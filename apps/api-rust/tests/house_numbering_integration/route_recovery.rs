//! Ports of `modules/house_numbering/tests/integration/test_route_recovery.py`.
//! UNVERIFIED: written without execution. Codes and road names carry a per-run tag because the
//! shared fixture keeps `route-tree-import:<code>` aliases and address paths for the project.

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

/// `seed(code, name, kind, parent, prefix, wkt, review)`: returns the import layer.
async fn seed(
    env: &Env,
    (code, name, kind, parent, prefix, wkt): (&str, &str, &str, &str, &str, &str),
    review: bool,
) -> Value {
    let extent = json!({"min_x": 0, "min_y": 0, "max_x": 300, "max_y": 300, "crs_code": 3857});
    let sid = env.seed_source("LineString", code, wkt, extent).await;
    let mut attrs = json!({
        "code": code, "name": name, "kind": kind, "parent": parent, "prefix": prefix,
    });
    if review {
        attrs["review_reason"] = json!("legacy");
    }
    sqlx::query("UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2")
        .bind(attrs)
        .bind(sid)
        .execute(&env.admin)
        .await
        .unwrap();
    json!({
        "source_id": sid.to_string(),
        "mapping": {
            "code": "code", "name": "name", "route_type": "kind",
            "parent_code": "parent", "prefix": "prefix",
        },
    })
}

fn key(layer: &Value, code: &str) -> String {
    format!("{}:{code}", layer["source_id"].as_str().unwrap())
}

/// Port of test_route_recovery.py::test_review_parent_suggestions_and_partial_apply
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn review_parent_suggestions_and_partial_apply() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let t = tag();
    let c = |code: &str| format!("{code}-{t}");
    let road = format!("Đường A {t}");
    let (r_code, a_code, b_code, x_code) = (c("R"), c("A"), c("B"), c("X"));
    let (a_name, b_name, x_name) = (
        format!("{road} hẻm C19"),
        format!("{road} hẻm C19/30A"),
        format!("{road} hẻm 99"),
    );

    let root = seed(
        &env,
        (&r_code, &road, "street", "", "", "LINESTRING(0 0,100 0)"),
        false,
    )
    .await;
    let a = seed(
        &env,
        (
            &a_code,
            &a_name,
            "street",
            "",
            "C19",
            "LINESTRING(30 0,30 30)",
        ),
        true,
    )
    .await;
    let b = seed(
        &env,
        (
            &b_code,
            &b_name,
            "alley",
            &a_code,
            "C19/30A",
            "LINESTRING(30 30,60 30)",
        ),
        true,
    )
    .await;
    let bad = seed(
        &env,
        (
            &x_code,
            &x_name,
            "alley",
            &r_code,
            "99",
            "LINESTRING(150 150,200 200)",
        ),
        true,
    )
    .await;
    let mut body = json!({"layers": [b.clone(), bad.clone(), a.clone(), root.clone()]});
    let preview_url = format!("{module}/route-import/preview");
    let apply_url = format!("{module}/route-import/apply");

    let (status, p) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    let rows: HashMap<String, &Value> = items(&p)
        .iter()
        .map(|r| (r["code"].as_str().unwrap().to_owned(), r))
        .collect();
    let row_a = rows[&a_code];
    assert_eq!(row_a["suggested_type"], "alley");
    assert_eq!(row_a["parent_suggestions"][0]["code"], r_code.as_str());
    assert_eq!(row_a["parent_suggestions"][0]["connected"], true);
    assert!(row_a["errors"]
        .as_array()
        .unwrap()
        .contains(&json!("review_required")));
    assert!(rows[&x_code]["errors"]
        .as_array()
        .unwrap()
        .contains(&json!("review_parent_not_connected")));

    body["overrides"] = json!({
        key(&a, &a_code): {"parent_code": r_code, "prefix": "C19", "route_type": "alley", "reviewed": true},
        key(&b, &b_code): {"parent_code": a_code, "prefix": "C19/30A", "reviewed": true},
        key(&bad, &x_code): {"parent_code": r_code, "prefix": "99", "reviewed": true},
    });
    let (status, p) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert!(p["ready"] == 3 && p["errors"] == 1, "{p}");
    let token = p["preview_token"].clone();

    for (selected, expected) in [
        (vec![key(&b, &b_code)], "ROUTE_PARENT_NOT_SELECTED"),
        (vec![key(&bad, &x_code)], "INVALID_ROUTE_SELECTION"),
        (
            vec![key(&root, &r_code), key(&root, &r_code)],
            "INVALID_ROUTE_SELECTION",
        ),
    ] {
        let (status, rejected) = env
            .post(
                Who::Owner,
                &apply_url,
                with(
                    &body,
                    json!({"preview_token": token, "selected_keys": selected}),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rejected}");
        assert_eq!(rejected["code"], expected);
    }
    let (status, stale) = env
        .post(
            Who::Owner,
            &apply_url,
            with(
                &body,
                json!({"preview_token": "f".repeat(64), "selected_keys": [key(&root, &r_code)]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    // Recovery stays opt-in: applying everything while one row still errors is refused.
    let (status, old) = env
        .post(
            Who::Owner,
            &apply_url,
            with(&body, json!({"preview_token": token})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{old}");
    let (status, ok) = env
        .post(
            Who::Owner,
            &apply_url,
            with(
                &body,
                json!({"preview_token": token, "selected_keys": [key(&root, &r_code), key(&a, &a_code), key(&b, &b_code)]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ok}");
    assert!(ok["created"] == 3 && ok["remaining"] == 1, "{ok}");

    let (_, routes) = env.get(Who::Owner, &format!("{module}/routes")).await;
    let routes: HashMap<String, &Value> = items(&routes)
        .iter()
        .map(|r| (r["name"].as_str().unwrap_or_default().to_owned(), r))
        .collect();
    // The failing alley X was not created (shared fixture: assert on this run's names only).
    assert!(routes.contains_key(&road) && !routes.contains_key(&x_name));
    assert_eq!(routes[&b_name]["parent_route_id"], routes[&a_name]["id"]);

    // Raw A was typed street, but an already recovered link remains authoritative.
    let (status, after) = env
        .post(Who::Owner, &preview_url, json!({"layers": body["layers"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert!(after["existing"] == 3 && after["errors"] == 1, "{after}");
}
