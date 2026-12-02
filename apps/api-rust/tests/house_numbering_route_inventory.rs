//! Port of modules/house_numbering/tests/test_hybrid_retention_contract.py without a database.
//! UNVERIFIED: written, never run.
//!
//! The frozen E15 inventory (contracts/runtime/engines/e15.json `http_routes`) lists the 72
//! retained house-numbering operations. Every one must be mounted on the built router, and none
//! may run business logic for an unauthenticated caller (Rust analogue of the Python
//! `project_access_guard` dependency check: the handler's session extractor rejects first).
//! Method/path presence is also pinned by spec066_route_inventory.rs; handler names are a
//! Python-only concept (DIFF) and are not compared here.
#![cfg(feature = "house-numbering")]

use std::collections::BTreeSet;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use serde_json::Value;
use tower::ServiceExt;

const SAMPLE_ID: &str = "00000000-0000-4000-8000-000000000001";

fn expected_routes() -> BTreeSet<(String, String)> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/runtime/engines/e15.json");
    let inventory: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read e15 inventory"))
            .expect("parse e15");
    let mut routes = BTreeSet::new();
    for route in inventory["http_routes"].as_array().expect("http_routes") {
        let path = route["path"].as_str().expect("route path");
        assert!(path.contains("/modules/house-numbering/"), "{path}");
        assert!(
            route["handler"]
                .as_str()
                .is_some_and(|name| !name.is_empty()),
            "{path}"
        );
        for method in route["methods"].as_array().expect("methods") {
            routes.insert((
                method.as_str().expect("method").to_ascii_uppercase(),
                path.to_owned(),
            ));
        }
    }
    routes
}

/// Replace every `{parameter}` with a syntactically valid UUID so that path extraction cannot
/// reject the request before the authentication extractor runs (`{kind}` is a plain string).
fn sample_path(mut path: &str) -> String {
    let mut out = String::new();
    while let Some((prefix, rest)) = path.split_once('{') {
        let (name, suffix) = rest.split_once('}').expect("closed route parameter");
        out.push_str(prefix);
        out.push_str(if name == "kind" {
            "register"
        } else {
            SAMPLE_ID
        });
        path = suffix;
    }
    out.push_str(path);
    out
}

#[tokio::test]
async fn retained_house_numbering_routes_are_mounted_and_deny_anonymous_callers() {
    let expected = expected_routes();
    assert_eq!(expected.len(), 72, "frozen E15 inventory drift");

    let state = AppState::new(AppConfig::default(), None).expect("database-free state");
    let app = build_router(state);
    let mut failures = Vec::new();
    for (method, route) in &expected {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::from_bytes(method.as_bytes()).expect("HTTP method"))
                    .uri(sample_path(route))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("infallible router");
        let status = response.status();
        // 404/405 would mean the operation is not mounted; 401/403 means it is mounted and guarded.
        if status != StatusCode::UNAUTHORIZED && status != StatusCode::FORBIDDEN {
            failures.push(format!("{method} {route}: {status}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} routes are unmounted or reachable anonymously:\n{}",
        failures.len(),
        expected.len(),
        failures.join("\n")
    );
}
