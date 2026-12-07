//! SPEC 102 SC-003: the read-only CAD reference route over the real HTTP router and PostGIS.
//! Checks that run before the bounded worker: CSRF, Read access for an invited editor,
//! tenant/project scope, DWG refusal, client-supplied placement refusal, the missing-placement
//! code, no storage key in any reply, and no conversion written. The worker itself is covered
//! by spec102_cad_reference_cli.rs. Disposable database only.

#[path = "../../../crates/ovg-storage/tests/common/mod.rs"]
mod common;

use axum::body::Body;
use http::{Request, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

const DXF: &[u8] = b"0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nA1\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n1\n20\n2\n30\n0\n0\nENDSEC\n0\nEOF\n";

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
        content_type: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("cookie", &self.cookies[who])
            .header("content-type", content_type);
        if csrf {
            request = request.header("x-openvietgis-csrf", &self.csrf[who]);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("cad-doc/"),
            "a reply must never carry a storage key: {text}"
        );
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn upload(&self, filename: &str, payload: &[u8]) -> Value {
        let boundary = "spec102boundary";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(payload);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let (status, created) = self
            .send(
                0,
                true,
                "POST",
                &format!("{}/cad/documents", self.base),
                &format!("multipart/form-data; boundary={boundary}"),
                body,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        created
    }

    async fn reference(
        &self,
        who: usize,
        csrf: bool,
        base: &str,
        doc: &Value,
        body: Value,
    ) -> (StatusCode, Value) {
        let uri = format!(
            "{base}/cad/documents/{}/versions/{}/reference",
            doc["id"].as_str().unwrap(),
            doc["version"]
        );
        self.send(
            who,
            csrf,
            "POST",
            &uri,
            "application/json",
            body.to_string().into_bytes(),
        )
        .await
    }
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn reference_route_is_read_only_scoped_and_fails_closed() {
    let s = common::seed().await;
    let store = std::env::temp_dir().join(format!("ovg-spec102-store-{}", Uuid::new_v4()));
    let cfg = AppConfig {
        csrf_secret: Some("spec102-reference-http-csrf".into()),
        artifact_store_dir: store.clone(),
        ..AppConfig::default()
    };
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
    let base = http.base.clone();
    let dxf = http.upload("site.dxf", DXF).await;

    // CSRF first; then the missing placement is a distinct code, not "stale".
    let (status, _) = http.reference(0, false, &base, &dxf, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for who in 0..2 {
        // The invited editor needs only Read.
        let (status, body) = http.reference(who, true, &base, &dxf, json!({})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["code"], "CAD_PLACEMENT_REQUIRED");
    }

    // The client never supplies placement numbers.
    let (status, body) = http
        .reference(
            0,
            true,
            &base,
            &dxf,
            json!({"placement": {"translation": [0, 0]}}),
        )
        .await;
    assert!(
        status.is_client_error() && status != StatusCode::CONFLICT,
        "{status} {body}"
    );

    // Another project or an unknown document is not found; nothing about it is revealed.
    let other = format!(
        "/api/v1/organizations/{}/projects/{}",
        s.org,
        Uuid::new_v4()
    );
    let (status, _) = http.reference(0, true, &other, &dxf, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let unknown = json!({"id": Uuid::new_v4().to_string(), "version": 1});
    let (status, _) = http.reference(0, true, &base, &unknown, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // DWG stays a stored original; the reference refuses it as unsupported.
    let mut dwg = b"AC1032".to_vec();
    dwg.extend_from_slice(&[0u8; 128]);
    let dwg = http.upload("site.dwg", &dwg).await;
    let (status, _) = http.reference(0, true, &base, &dwg, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // No reference call created a conversion record.
    let (status, conversions) = http
        .send(
            0,
            false,
            "GET",
            &format!("{base}/cad/conversions"),
            "application/json",
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{conversions}");
    assert_eq!(conversions["items"], json!([]));
    let _ = std::fs::remove_dir_all(store);
}
