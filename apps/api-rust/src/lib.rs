//! OpenVietGIS Rust modular monolith HTTP server library.

pub(crate) mod cad_bridge;
mod cad_dxf;
mod cad_import;
mod cad_worker;
pub use identity::account::identity_account_cli;
pub use identity::migration::identity_migration_cli;
pub mod cartography;
pub(crate) mod catalog;
pub(crate) mod catalog_write;
pub(crate) mod collaboration;
pub mod config;
pub mod connectors;
pub(crate) mod edit_auth;
pub(crate) mod editing;
pub mod error;
pub(crate) mod extensions;
pub(crate) mod external_sources;
pub(crate) mod field_offline;
pub mod field_snapshot;
mod field_worker;
pub mod forwarded;
pub(crate) mod gis_access;
#[cfg(feature = "house-numbering")]
pub(crate) mod house_numbering;
mod vector_export;
/// Without the official module compiled in, Core mounts no house-numbering routes.
#[cfg(not(feature = "house-numbering"))]
pub(crate) mod house_numbering {
    pub(crate) fn router() -> axum::Router<crate::AppState> {
        axum::Router::new()
    }
}
pub(crate) mod identity;
mod invitation_mail;
mod legacy_json;
pub(crate) mod managed_sync;
pub(crate) mod map_render;
pub mod metrics;
pub mod middleware;
pub(crate) mod navigation;
pub(crate) mod ogc;
mod oidc_worker;
pub(crate) mod ops;
pub(crate) mod org_chat;
pub(crate) mod presence;
pub(crate) mod processing;
pub(crate) mod processing_models;
pub(crate) mod professional;
mod provider_native;
mod provider_worker;
pub(crate) mod queries;
mod raster_compute;
pub mod raster_policy;
pub mod routes;
pub(crate) mod spatial_replay;
pub mod state;
pub(crate) mod team;
pub(crate) mod tenancy;
pub(crate) mod three_d;
pub mod tile_cache;
pub(crate) mod tilesets;
pub(crate) mod tilesets_codec;
pub(crate) mod transfers;
pub use transfers::inspection_file::{
    convert_vector_request, inspect_file_request, inspect_shapefile_request,
};
pub(crate) mod workbench_layout;

use axum::http::{header, HeaderName, HeaderValue, Method};
use axum::middleware as axum_mw;
use axum::Router;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

pub use config::AppConfig;
pub use error::ApiError;
pub use state::AppState;

/// Initialize structured `tracing` logging (JSON or compact human-readable).
pub fn init_tracing(json_logs: bool) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,openvietgis_api_rust=debug,tower_http=info"));

    let registry = tracing_subscriber::registry().with(filter);
    if json_logs {
        let _ = registry
            .with(tracing_subscriber::fmt::layer().json())
            .try_init();
    } else {
        let _ = registry
            .with(tracing_subscriber::fmt::layer().compact())
            .try_init();
    }
}

/// Construct the full Axum `Router` with CORS, tracing, request ID correlation, and error contracts.
pub fn build_router(state: AppState) -> Router {
    let allowed_origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    let cors = CorsLayer::new()
        .allow_origin(allowed_origins)
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            HeaderName::from_static("x-openvietgis-csrf"),
            HeaderName::from_static("x-request-id"),
        ]);

    Router::new()
        .nest("/api/v1", routes::api_v1_router())
        .fallback(routes::fallback_not_found)
        .layer(axum_mw::from_fn(middleware::guard_handler))
        .layer(cors)
        // Same span as tower-http's DefaultMakeSpan, but the URI is redacted.
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::extract::Request| {
                tracing::debug_span!(
                    "request",
                    method = %request.method(),
                    uri = %middleware::loggable_uri(request.uri()),
                    version = ?request.version(),
                )
            }),
        )
        .layer(axum_mw::from_fn_with_state(
            state.clone(),
            middleware::request_id_and_metrics,
        ))
        .with_state(state)
}

pub use connectors::transfer_worker::connector_transfer_cli;
#[cfg(feature = "house-numbering")]
pub use house_numbering::export_cli as house_numbering_export_cli;
#[cfg(feature = "house-numbering")]
pub use house_numbering::import_cli as house_numbering_import_cli;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http::{Request, StatusCode};
    use serde_json::Value;
    use tower::ServiceExt;

    async fn json_body(response: axum::response::Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn health_live_ready_metrics_and_error_envelope_contracts() {
        let state = AppState::new(AppConfig::default(), None).unwrap();
        let app = build_router(state);
        let expected_modules = usize::from(cfg!(feature = "house-numbering"));

        // 1. GET /api/v1/health/live -> 200 {"status": "ok"} + x-request-id propagation
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health/live")
                    .header("x-request-id", "test-req-42")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get("x-request-id").unwrap(), "test-req-42");
        assert_eq!(json_body(res).await["status"], "ok");

        // 2. GET /api/v1/health/ready without DB -> 503 {"status": "not_ready", "database": "unavailable"}
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health/ready")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = json_body(res).await;
        assert_eq!(body["status"], "not_ready");
        assert_eq!(body["database"], "unavailable");

        // 3. GET /api/v1/health -> 200 summary
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = json_body(res).await;
        assert_eq!(body["runtime"], "rust");
        assert_eq!(body["modules_registered"], expected_modules);

        // 4. GET /api/v1/ops/metrics -> Prometheus text format
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/ops/metrics")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let ct = res
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(ct.starts_with("text/plain; version=0.0.4"));
        let text = String::from_utf8(
            axum::body::to_bytes(res.into_body(), 1024 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(text.starts_with("# HELP openvietgis_up "));
        assert!(text.contains("openvietgis_database_ready 0\n"));
        assert!(text.contains("ovg_http_requests_total"));
        assert!(text.contains(&format!("ovg_registered_modules_total {expected_modules}")));

        // 5. GET /api/v1/modules -> house_numbering registered via SDK
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/modules")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = json_body(res).await;
        let modules = body["modules"].as_array().unwrap();
        assert_eq!(modules.len(), expected_modules);
        if cfg!(feature = "house-numbering") {
            assert_eq!(modules[0]["extension_key"], "house_numbering");
        }

        // 6. Unknown route -> 404 structured ErrorEnvelope with request_id
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/does-not-exist")
                    .header("x-request-id", "req-404")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            "private, no-store"
        );
        let body = json_body(res).await;
        assert_eq!(body["code"], "NOT_FOUND");
        assert_eq!(body["request_id"], "req-404");
    }
}
