//! SPEC 103 SC-002: with the default config (Cloud off, no database) every Cloud route answers
//! 404 with a generic body, to anonymous callers and to bearer callers alike.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use openvietgis_api_rust::{routes, AppConfig, AppState};
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn cloud_routes_answer_404_before_authentication_when_cloud_is_off() {
    let app = Router::new()
        .nest("/api/v1", routes::api_v1_router())
        .with_state(AppState::new(AppConfig::default(), None).unwrap());
    let p = "/api/v1/organizations/11000000-0000-0000-0000-000000000001/projects/22000000-0000-0000-0000-000000000002";
    let upload = format!("{p}/cloud-uploads/33000000-0000-0000-0000-000000000003");
    let layer = format!("{p}/raster/layers/44000000-0000-0000-0000-000000000004");
    let routes = [
        ("GET", format!("{p}/cloud-storage/quota")),
        ("GET", format!("{p}/cloud-uploads")),
        ("POST", format!("{p}/cloud-uploads")),
        ("GET", upload.clone()),
        ("POST", format!("{upload}/resume")),
        ("POST", format!("{upload}/parts/1/presign")),
        ("POST", format!("{upload}/complete")),
        ("POST", format!("{upload}/abort")),
        ("POST", format!("{p}/raster/layers/from-cloud-upload")),
        ("GET", format!("{layer}/tiles/0/0/0.webp")),
        ("GET", format!("{layer}/tilejson")),
    ];
    for bearer in [None, Some("Bearer ovg_test_token")] {
        for (method, uri) in &routes {
            let mut request = Request::builder()
                .method(*method)
                .uri(uri)
                .header("content-type", "application/json");
            if let Some(bearer) = bearer {
                request = request.header("authorization", bearer);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::from("{}")).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{method} {uri} {bearer:?}"
            );
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            if !body.is_empty() {
                let value: Value = serde_json::from_slice(&body).unwrap();
                let detail = value["detail"].as_str().unwrap_or_default();
                assert!(
                    value.as_object().is_some_and(|o| o.len() == 1)
                        && ["Not Found", "Tile not found"].contains(&detail),
                    "{method} {uri}: {value}"
                );
            }
        }
    }
}
