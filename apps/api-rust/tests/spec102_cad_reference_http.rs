//! SPEC 102 SC-003: the read-only CAD reference route over the real HTTP router and PostGIS.
//! Checks that run before the bounded worker: CSRF, Read access for an invited editor,
//! tenant/project scope (another organization included), service credentials and GIS-scoped
//! accounts refused, DWG refusal, client-supplied placement refusal, the missing-placement
//! code, no storage key in any reply, and no conversion written. The worker itself is covered
//! by spec102_cad_reference_cli.rs. Disposable database only.

#[path = "../../../crates/ovg-storage/tests/common/mod.rs"]
mod common;

use axum::body::Body;
use http::{Request, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use ovg_storage::tenancy::{GrantInput, TenantTx};
use serde_json::{json, Value};
use std::collections::BTreeSet;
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
        self.reply(request.body(Body::from(body)).unwrap()).await
    }

    /// A service principal: bearer only, no browser cookie and no CSRF.
    async fn bearer(
        &self,
        token: &str,
        method: &str,
        uri: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        self.reply(request).await
    }

    async fn reply(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.app.clone().oneshot(request).await.unwrap();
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

    // Another organization: neither side can reach the document across the tenant boundary.
    let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let mut tx = TenantTx::begin(&s.pool, s.b.0, s.b.1, "SPEC102 B")
        .await
        .unwrap();
    let (foreign, _) = tx
        .create_organization("SPEC102 foreign", &format!("f102-{tag}"))
        .await
        .unwrap();
    let foreign_project = tx
        .create_project(foreign.id, None, "Foreign", &format!("foreign-{tag}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let foreign_base = format!(
        "/api/v1/organizations/{}/projects/{}",
        foreign.id, foreign_project.id
    );
    // B owns the foreign organization: it passes that scope, and the document lookup there
    // cannot see A's document. A is not a member: refused before any document lookup.
    let (status, body) = http
        .reference(1, true, &foreign_base, &dxf, json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert!(body.to_string().contains("CAD version not found"), "{body}");
    let (status, body) = http
        .reference(0, true, &foreign_base, &dxf, json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert!(
        !body.to_string().contains("CAD version not found"),
        "{body}"
    );

    // A service credential that can read the project is still refused decoded CAD.
    let mut tx = TenantTx::begin(&s.pool, s.a.0, s.a.1, "SPEC102 A")
        .await
        .unwrap();
    let principal = tx
        .create_principal(s.org, "spec102-reader", None)
        .await
        .unwrap();
    let principal_id: Uuid = principal["id"].as_str().unwrap().parse().unwrap();
    tx.create_grant(
        s.org,
        GrantInput {
            subject_kind: "service_principal",
            subject_id: principal_id,
            scope_kind: "project",
            workspace_id: None,
            project_id: Some(s.project),
            role: "viewer",
        },
    )
    .await
    .unwrap();
    let credential = tx
        .issue_credential(
            s.org,
            principal_id,
            "spec102",
            Some(BTreeSet::from(["project.read".to_owned()])),
            None,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let secret = credential["secret"].as_str().unwrap().to_owned();
    let (status, layers) = http
        .bearer(&secret, "GET", &format!("{base}/layers"), Vec::new())
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the credential itself is valid: {layers}"
    );
    let layer_id = layers["items"][0]["id"].as_str().unwrap().to_owned();
    let uri = format!(
        "{base}/cad/documents/{}/versions/{}/reference",
        dxf["id"].as_str().unwrap(),
        dxf["version"]
    );
    let (status, body) = http.bearer(&secret, "POST", &uri, b"{}".to_vec()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(
        body.to_string()
            .contains("CAD references require a signed-in user"),
        "{body}"
    );

    // A GIS-scoped account cannot get a file-level reference: entities cannot be redacted.
    let (status, rule) = http
        .send(
            0,
            true,
            "POST",
            &format!("{base}/access/rules"),
            "application/json",
            json!({"user_id": s.b.0, "layer_id": layer_id, "actions": ["read"]})
                .to_string()
                .into_bytes(),
        )
        .await;
    assert!(status.is_success(), "{status} {rule}");
    let (status, body) = http.reference(1, true, &base, &dxf, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(
        body.to_string().contains("phạm vi GIS"),
        "GIS_SCOPE_DENIED: {body}"
    );
    let (status, _) = http.reference(0, true, &base, &dxf, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "the owner is not scoped");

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
