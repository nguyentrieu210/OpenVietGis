//! Port of modules/house_numbering/tests/integration/test_integration_address_lookup.py
use crate::documents_exports::seed_world;
use crate::support::{self, unique, Env, Who};
use axum::body::Body;
use http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::HashSet;
use tower::ServiceExt;
use uuid::Uuid;

/// GET without a session cookie, optionally with a service bearer credential.
/// Returns `(status, cache-control, body)`; the harness `Env::get` only speaks cookie auth.
async fn raw_get(
    env: &Env,
    path: &str,
    bearer: Option<&str>,
) -> (StatusCode, Option<String>, Value) {
    let mut request = Request::builder().uri(path);
    if let Some(secret) = bearer {
        request = request.header("authorization", format!("Bearer {secret}"));
    }
    let response = env
        .app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let cache = response
        .headers()
        .get("cache-control")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        cache,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Port of test_integration_address_lookup.py::test_approved_addresses_only_and_credential_scope
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn approved_addresses_only_and_credential_scope() {
    let env = support::fixture().await;
    let world = seed_world(&env).await;
    let hn = env.hn();
    let org = env.org_path();
    let b = &world.buildings;

    // A known synthetic draft must not appear in the integration projection.
    sqlx::query("UPDATE house_numbering.address_numbers SET kind='proposed' WHERE building_id=$1")
        .bind(b[5].parse::<Uuid>().unwrap())
        .execute(&env.admin)
        .await
        .unwrap();

    let endpoint = format!("{hn}/integrations/v1/addresses");
    // Neither session cookie nor bearer credential.
    let (status, _, _) = raw_get(&env, &format!("{endpoint}?query=10"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, app) = env
        .post(
            Who::Owner,
            &format!("{org}/service-principals"),
            json!({"name": unique("address-partner")}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{app}");
    let app_id = app["id"].as_str().unwrap().to_owned();
    let (status, grant) = env
        .post(
            Who::Owner,
            &format!("{org}/grants"),
            json!({
                "subject_kind": "service_principal",
                "subject_id": app_id,
                "scope_kind": "project",
                "project_id": env.project.to_string(),
                "role": "viewer",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{grant}");
    let (status, issued) = env
        .post(
            Who::Owner,
            &format!("{org}/service-principals/{app_id}/credentials"),
            json!({"name": "readonly", "permission_ceiling": ["project.read"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let secret = issued["secret"].as_str().unwrap().to_owned();
    let credential_id = issued["id"].as_str().unwrap().to_owned();

    // limit=100 (the maximum): the fixture project is shared, other approved rows may match "10".
    let (status, cache, data) = raw_get(
        &env,
        &format!("{endpoint}?query=10&limit=100"),
        Some(&secret),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(cache.as_deref(), Some("no-store"));
    assert_eq!(data["crs"], "EPSG:4326");
    let items = data["items"].as_array().unwrap();
    let ids: HashSet<&str> = items
        .iter()
        .map(|row| row["address_id"].as_str().unwrap())
        .collect();
    for approved in &b[..5] {
        assert!(
            ids.contains(approved.as_str()),
            "approved building {approved} missing"
        );
    }
    assert!(
        !ids.contains(b[5].as_str()),
        "draft building leaked into the integration projection"
    );
    let expected_keys: HashSet<&str> = [
        "address_id",
        "house_number",
        "street",
        "area",
        "longitude",
        "latitude",
    ]
    .into_iter()
    .collect();
    for row in items {
        let keys: HashSet<&str> = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, expected_keys);
        let (lon, lat) = (
            row["longitude"].as_f64().unwrap(),
            row["latitude"].as_f64().unwrap(),
        );
        assert!((-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat));
    }
    // Exact numbers: the unique route token (route names are searched too) isolates this test's rows.
    let (status, _, scoped) = raw_get(
        &env,
        &format!("{endpoint}?query={}&limit=100", world.token),
        Some(&secret),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{scoped}");
    let numbers: HashSet<&str> = scoped["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["house_number"].as_str().unwrap())
        .collect();
    assert_eq!(
        numbers,
        ["100", "102", "104", "106", "108"].into_iter().collect()
    );
    assert_eq!(scoped["items"].as_array().unwrap().len(), 5);

    // LIKE wildcards are literal.
    let (status, _, wildcard) =
        raw_get(&env, &format!("{endpoint}?query=%25_"), Some(&secret)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(wildcard["items"], json!([]));
    // Query shorter than two characters.
    let (status, _, _) = raw_get(&env, &format!("{endpoint}?query=1"), Some(&secret)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // The credential is bound to its organization.
    // DIFF: Python targets a second seeded world; the harness has one tenant, so an unrelated
    // organization/project id pair stands in for it.
    let (status, _, _) = raw_get(
        &env,
        &format!(
            "/api/v1/organizations/{}/projects/{}/modules/house-numbering/integrations/v1/addresses?query=10",
            Uuid::new_v4(),
            Uuid::new_v4()
        ),
        Some(&secret),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Service credentials cannot read protected household data.
    // DIFF: the Rust handler requires a human session, so a bearer-only caller is rejected as
    // unauthenticated (401) instead of forbidden (403); both deny access.
    let (status, _, body) = raw_get(
        &env,
        &format!("{hn}/buildings/{}/private-households?purpose=test", b[0]),
        Some(&secret),
    )
    .await;
    assert!(
        status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN,
        "{status} {body}"
    );
    // ...but the credential still reads project layers within its ceiling.
    let (status, _, body) = raw_get(
        &env,
        &format!("{}/layers", env.project_path()),
        Some(&secret),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, _) = env
        .post(
            Who::Owner,
            &format!("{org}/service-principals/{app_id}/credentials/{credential_id}/revoke"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = raw_get(&env, &format!("{endpoint}?query=10"), Some(&secret)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
