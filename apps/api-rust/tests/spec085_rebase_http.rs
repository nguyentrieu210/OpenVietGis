//! SPEC 085 §06A rebase over the real HTTP router and PostGIS (spec085-rebase-candidate build).
//! Two distinct browser editors: strict commits stay strict, an explicit versioned profile
//! rebases provably independent edits, replay returns the original receipt, unknown or
//! combined options are refused, CSRF and tenant scope are enforced. Disposable database only.
#![cfg(feature = "spec085-rebase-candidate")]

#[path = "../../../crates/ovg-storage/tests/common/mod.rs"]
mod common;

use axum::body::Body;
use http::{Request, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

struct Http {
    app: axum::Router,
    base: String,
    cookies: [String; 2],
    csrf: [String; 2],
}

impl Http {
    async fn send(
        &self,
        who: usize,
        csrf: bool,
        method: &str,
        uri: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("cookie", &self.cookies[who])
            .header("content-type", "application/json");
        if csrf {
            request = request.header("x-openvietgis-csrf", &self.csrf[who]);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn commit(&self, who: usize, source: Uuid, body: Value) -> (StatusCode, Value) {
        let uri = format!("{}/sources/{source}/changesets", self.base);
        self.send(who, true, "POST", &uri, body).await
    }
}

fn point(lon: f64, lat: f64) -> Value {
    json!({"type": "Point", "coordinates": [lon, lat]})
}

fn create(fid: &str, lon: f64, lat: f64) -> Value {
    json!({"op_type": "create", "feature_id": fid, "geometry": point(lon, lat),
           "properties": {"code": "base", "ward": "W1", "metric_val": 1, "active": true}})
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn http_rebase_profiles_two_editors_csrf_and_tenant_scope() {
    let s = common::seed().await;
    let mut cfg = AppConfig::default();
    cfg.csrf_secret = Some("spec085-rebase-http-csrf".into());
    let app = build_router(AppState::new(cfg, Some(s.pool.clone())).unwrap());
    let cookies = s.tokens.clone().map(|token| format!("ovg_session={token}"));
    let mut csrf = [String::new(), String::new()];
    for who in 0..2 {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/auth/csrf")
                    .header("cookie", &cookies[who])
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .unwrap();
        csrf[who] = serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned();
    }
    let http = Http {
        app,
        base: format!("/api/v1/organizations/{}/projects/{}", s.org, s.project),
        cookies,
        csrf,
    };
    let prefix = format!("h085-{}", Uuid::new_v4().simple());
    let (f1, f2, f3) = (
        format!("{prefix}-1"),
        format!("{prefix}-2"),
        format!("{prefix}-3"),
    );
    let op = |name: &str| format!("{prefix}-{name}");
    let body = |id: String, base: &Value, operations: Value| {
        json!({"operation_id": id, "base_content_revision": base, "base_schema_revision": s.schema,
               "summary": "SPEC085 HTTP rebase", "operations": operations})
    };

    let (status, versions) = http
        .send(
            0,
            false,
            "POST",
            &format!("{}/sources/{}/feature-versions", http.base, s.source),
            json!({"feature_ids": [f1]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{versions}");
    assert_eq!(versions["schema_revision"], s.schema);
    let (status, seeded) = http
        .commit(
            0,
            s.source,
            body(
                op("seed"),
                &versions["content_revision"],
                json!([create(&f1, 105.0, 21.0), create(&f2, 106.0, 22.0)]),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{seeded}");
    let base = seeded["resulting_content_revision"].clone();

    // CSRF is required on a write, before anything is decoded or committed.
    let uri = format!("{}/sources/{}/changesets", http.base, s.source);
    let (status, _) = http
        .send(
            1,
            false,
            "POST",
            &uri,
            body(op("no-csrf"), &base, json!([create(&f3, 108.0, 23.0)])),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A moves feature 1; B, still on `base`, is refused strictly and rebased only on request.
    let (status, moved) = http
        .commit(
            0,
            s.source,
            body(
                op("a-move"),
                &base,
                json!([{"op_type": "update", "feature_id": f1, "geometry": point(105.0001, 21.0)}]),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{moved}");
    let b_edit = json!([create(&f3, 108.0, 23.0), {"op_type": "update", "feature_id": f2, "geometry": point(106.0001, 22.0)}]);
    let (status, strict) = http
        .commit(1, s.source, body(op("b-strict"), &base, b_edit.clone()))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{strict}");
    assert_eq!(strict["code"], "STALE_CONTENT_REVISION");
    let mut rebase_request = body(op("b-features"), &base, b_edit.clone());
    rebase_request["rebase_policy"] = json!("independent-features-v1");
    let (status, rebased) = http.commit(1, s.source, rebase_request.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{rebased}");
    assert_eq!(
        rebased["base_content_revision"],
        moved["resulting_content_revision"]
    );
    let (status, replay) = http.commit(1, s.source, rebase_request.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{replay}");
    assert_eq!(replay, rebased, "replay returns the original receipt");

    // A dependent geometry edit fails closed and writes nothing.
    let mut touched = body(
        op("b-touched"),
        &base,
        json!([{"op_type": "update", "feature_id": f1, "geometry": point(105.5, 21.5)}]),
    );
    touched["rebase_policy"] = json!("independent-features-v1");
    let (status, conflict) = http.commit(1, s.source, touched).await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(conflict["code"], "FEATURE_REBASE_CONFLICT");

    // Unknown profile, a non-string profile, or a profile combined with prevent_overlap is invalid.
    for (key, value) in [
        ("rebase_policy", json!("independent-everything-v9")),
        ("rebase_policy", json!(true)),
    ] {
        let mut bad = body(
            op("bad"),
            &base,
            json!([create(&format!("{prefix}-4"), 109.0, 24.0)]),
        );
        bad[key] = value;
        assert_eq!(
            http.commit(1, s.source, bad).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let mut combined = body(
        op("combined"),
        &base,
        json!([create(&format!("{prefix}-4"), 109.0, 24.0)]),
    );
    combined["rebase_policy"] = json!("independent-features-v1");
    combined["prevent_overlap"] = json!(true);
    assert_eq!(
        http.commit(1, s.source, combined).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Another tenant's path is not distinguishable from an absent one.
    let foreign = format!(
        "/api/v1/organizations/{}/projects/{}/sources/{}/changesets",
        Uuid::new_v4(),
        s.project,
        s.source
    );
    let mut elsewhere = body(
        op("foreign"),
        &base,
        json!([create(&format!("{prefix}-5"), 109.0, 24.0)]),
    );
    elsewhere["rebase_policy"] = json!("independent-features-v1");
    let (status, _) = http.send(1, true, "POST", &foreign, elsewhere).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Nothing from the refused requests was written: the head is still B's rebased commit.
    let (_, after) = http
        .send(
            0,
            false,
            "POST",
            &format!("{}/sources/{}/feature-versions", http.base, s.source),
            json!({"feature_ids": [f1]}),
        )
        .await;
    assert_eq!(
        after["content_revision"],
        rebased["resulting_content_revision"]
    );
}
