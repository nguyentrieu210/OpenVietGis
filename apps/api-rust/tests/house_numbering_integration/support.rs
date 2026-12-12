//! Shared harness for the ignored House Numbering PostGIS/HTTP integration tests.
//! Ports the Python suites under modules/house_numbering/tests/integration/**
//! to exercise the native API and its PostGIS storage.
//!
//! Fixture contract (fixture must be disposable and migrated
//! through the core chain and the house_numbering module chain; tests MUTATE it and
//! namespace their rows with random suffixes, so never point this at shared data):
//!   OVG_HN_TEST_ISOLATED=1
//!   OVG_HN_TEST_RUNTIME_URL   runtime-role database URL used by the API under test
//!   OVG_HN_TEST_ADMIN_URL     admin URL used only to seed `spatial.*` fixture rows
//!   OVG_HN_TEST_ORG, OVG_HN_TEST_PROJECT   tenant ids
//!   OVG_HN_TEST_OWNER_COOKIE  `ovg_session=...` of a human with project manage
//!   OVG_HN_TEST_MEMBER_COOKIE `ovg_session=...` of a lower-privileged project member
//!   OVG_HN_TEST_OUTSIDER_COOKIE `ovg_session=...` of a human outside the organization
//!   OVG_HN_TEST_ARTIFACT_ROOT   optional existing absolute directory owned by the test run
//! Run: `cargo test -p openvietgis-api-rust --test house_numbering_integration -- --ignored --test-threads=1`

#![allow(dead_code)]

use axum::body::Body;
use axum::Router;
use http::{Method, Request, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tower::ServiceExt;
use uuid::Uuid;

pub const IGNORE: &str =
    "requires an authorized disposable migrated PostGIS fixture (see support.rs); mutates it";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Owner,
    Member,
    Outsider,
}

pub struct Env {
    pub app: Router,
    pub admin: sqlx::PgPool,
    pub org: Uuid,
    pub project: Uuid,
    cookies: [String; 3],
}

fn var(name: &str) -> String {
    std::env::var(format!("OVG_HN_TEST_{name}"))
        .unwrap_or_else(|_| panic!("OVG_HN_TEST_{name} is required (see support.rs)"))
}

/// Connect the API under test and the admin seeding pool.
pub async fn fixture() -> Env {
    let artifact_root = std::env::var_os("OVG_HN_TEST_ARTIFACT_ROOT").map(|root| {
        let root = PathBuf::from(root);
        assert!(root.is_absolute(), "test artifact root must be absolute");
        let root = root.canonicalize().expect("resolve test artifact root");
        assert!(root.is_dir(), "test artifact root must be a directory");
        root
    });
    fixture_with_artifacts(artifact_root.as_deref()).await
}

pub async fn fixture_with_artifacts(artifact_root: Option<&Path>) -> Env {
    assert_eq!(
        var("ISOLATED"),
        "1",
        "never run against shared or production data"
    );
    // Import/export/document routes re-exec the API binary beside the current exe
    // (field_snapshot::reader_executable); in a test binary that is target/*/deps.
    let reader = snapshot_reader();
    if !reader.exists() {
        std::fs::copy(env!("CARGO_BIN_EXE_openvietgis-api-rust"), &reader).unwrap();
    }
    let runtime = ovg_storage::DbPool::connect(&var("RUNTIME_URL"), Default::default())
        .await
        .unwrap();
    let admin = sqlx::PgPool::connect(&var("ADMIN_URL")).await.unwrap();
    from_fixture_parts(
        runtime,
        admin,
        var("ORG").parse().unwrap(),
        var("PROJECT").parse().unwrap(),
        [
            var("OWNER_COOKIE"),
            var("MEMBER_COOKIE"),
            var("OUTSIDER_COOKIE"),
        ],
        artifact_root,
    )
}

#[allow(clippy::field_reassign_with_default)]
pub(super) fn from_fixture_parts(
    runtime: ovg_storage::DbPool,
    admin: sqlx::PgPool,
    org: Uuid,
    project: Uuid,
    cookies: [String; 3],
    artifact_root: Option<&Path>,
) -> Env {
    let mut config = AppConfig::default();
    config.api_public_base_url = "https://gis.example.invalid".into();
    config.session_cookie_secure = true;
    config.csrf_secret = Some("fixture-csrf-secret".into());
    if let Some(root) = artifact_root {
        config.artifact_store_dir = root.to_path_buf();
    }
    Env {
        app: build_router(AppState::new(config, Some(runtime)).unwrap()),
        admin,
        org,
        project,
        cookies,
    }
}

pub fn snapshot_reader() -> PathBuf {
    std::env::current_exe().unwrap().with_file_name(format!(
        "openvietgis-api-rust{}",
        std::env::consts::EXE_SUFFIX
    ))
}

pub fn unique(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4().simple())
}

impl Env {
    pub fn org_path(&self) -> String {
        format!("/api/v1/organizations/{}", self.org)
    }

    pub fn project_path(&self) -> String {
        format!("{}/projects/{}", self.org_path(), self.project)
    }

    /// `/api/v1/organizations/{org}/projects/{project}/modules/house-numbering`
    pub fn hn(&self) -> String {
        format!("{}/modules/house-numbering", self.project_path())
    }

    fn cookie(&self, who: Who) -> &str {
        &self.cookies[who as usize]
    }

    async fn csrf(&self, who: Who) -> String {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/auth/csrf")
                    .header("cookie", self.cookie(who))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "csrf endpoint");
        parse(response).await.1["token"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn send(
        &self,
        who: Who,
        method: Method,
        path: &str,
        ctype: &str,
        body: Vec<u8>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method.clone())
            .uri(path)
            .header("cookie", self.cookie(who));
        if method != Method::GET {
            request = request.header("x-openvietgis-csrf", self.csrf(who).await);
        }
        if !body.is_empty() {
            request = request.header("content-type", ctype);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        parse(response).await
    }

    /// JSON request; returns `(status, body)` (`Value::Null` for empty or non-JSON bodies).
    pub async fn call(
        &self,
        who: Who,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let bytes = body.map(|v| v.to_string().into_bytes()).unwrap_or_default();
        self.send(who, method, path, "application/json", bytes)
            .await
    }

    pub async fn get(&self, who: Who, path: &str) -> (StatusCode, Value) {
        self.call(who, Method::GET, path, None).await
    }

    pub async fn post(&self, who: Who, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    pub async fn patch(&self, who: Who, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PATCH, path, Some(body)).await
    }

    /// Raw GET returning `(status, content-type, bytes)` for artifact/export downloads.
    pub async fn download(&self, who: Who, path: &str) -> (StatusCode, String, Vec<u8>) {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("cookie", self.cookie(who))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let ctype = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap();
        (status, ctype, bytes.to_vec())
    }

    /// `multipart/form-data` POST with text fields and one file part named `file`.
    pub async fn multipart(
        &self,
        who: Who,
        path: &str,
        fields: &[(&str, &str)],
        file: (&str, &str, &[u8]), // (filename, content-type, bytes)
    ) -> (StatusCode, Value) {
        let boundary = format!("hn-{}", Uuid::new_v4().simple());
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
        }
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", file.0, file.1).bytes());
        body.extend(file.2);
        body.extend(format!("\r\n--{boundary}--\r\n").bytes());
        self.send(
            who,
            Method::POST,
            path,
            &format!("multipart/form-data; boundary={boundary}"),
            body,
        )
        .await
    }

    /// Register the official module in the organization and activate it in the project
    /// (idempotent). Returns the manifest id.
    pub async fn activate_house_numbering(&self) -> String {
        let (status, manifest) = self
            .post(
                Who::Owner,
                &format!(
                    "{}/extensions/official/house_numbering/register",
                    self.org_path()
                ),
                json!({}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{manifest}");
        let id = manifest["id"].as_str().unwrap().to_owned();
        let (status, body) = self
            .post(
                Who::Owner,
                &format!("{}/extensions/activations", self.project_path()),
                json!({"manifest_id": id}),
            )
            .await;
        assert!(
            status == StatusCode::CREATED || status == StatusCode::CONFLICT,
            "{status} {body}"
        );
        id
    }

    /// Port of `_seed_source` in test_house_numbering_runtime.py: one active, ready
    /// `reference_fixture` source (EPSG:3857) holding one feature. Returns the source id.
    pub async fn seed_source(
        &self,
        family: &str,
        feature_id: &str,
        wkt: &str,
        extent: Value,
    ) -> Uuid {
        let source = Uuid::new_v4();
        let (content, schema, manifest) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        sqlx::query(
            "INSERT INTO spatial.data_sources (
                id, organization_id, project_id, name, kind, reference_key, fixture_version,
                manifest_digest, source_asset_id, lifecycle, validation_state, validation_reason,
                source_crs, stored_crs, schema_state, geometry_family, dimensions,
                feature_count_state, feature_count, extent_state, extent,
                catalog_revision, content_revision, schema_revision, created_at, updated_at, retired_at
             ) VALUES ($1,$2,$3,$4,'reference_fixture',$5,'hn-test-v1',$6,NULL,'active','ready',NULL,
                3857,3857,'known',$7,'XY','known',1,'available',$8,1,$9,$10,now(),now(),NULL)",
        )
        .bind(source)
        .bind(self.org)
        .bind(self.project)
        .bind(format!("HN test {family}"))
        .bind(format!("hn_ref_{}", source.simple()))
        .bind(&manifest)
        .bind(family)
        .bind(extent)
        .bind(&content)
        .bind(&schema)
        .execute(&self.admin)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO spatial.reference_features (
                organization_id,project_id,source_id,feature_id,attributes,geometry,
                geometry_state,content_revision,schema_revision
             ) VALUES ($1,$2,$3,$4,'{}'::jsonb,ST_GeomFromText($5,3857),'present',$6,$7)",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(source)
        .bind(feature_id)
        .bind(wkt)
        .bind(&content)
        .bind(&schema)
        .execute(&self.admin)
        .await
        .unwrap();
        source
    }
}

async fn parse(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
