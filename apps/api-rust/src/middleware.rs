//! Request ID correlation and HTTP metrics middleware.

use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;
use std::time::Instant;
use uuid::Uuid;

use crate::state::AppState;

pub static REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Request extension holding the active correlation request ID.
#[derive(Debug, Clone)]
pub struct RequestId(pub String);

pub async fn request_id_and_metrics(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let req_id = req
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(ToString::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    req.extensions_mut().insert(RequestId(req_id.clone()));
    let started = Instant::now();
    let mut response = next.run(req).await;
    state
        .metrics
        .record_request(response.status().as_u16(), started.elapsed());

    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ) && !response.headers().contains_key(header::CACHE_CONTROL)
    {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }

    if let Ok(val) = req_id.parse() {
        response
            .headers_mut()
            .insert(REQUEST_ID_HEADER.clone(), val);
    }
    response
}

/// Query keys that carry credentials (`access_token` is accepted by the OGC services).
const SECRET_QUERY_KEYS: [&str; 1] = ["access_token"];

/// The request URI for logs and spans, with credential query values replaced by `REDACTED`.
/// Keys are compared decoded and case-insensitively, so `ACCESS%5Ftoken=` is caught too.
pub fn loggable_uri(uri: &Uri) -> String {
    let full = uri.to_string();
    let Some((head, query)) = full.split_once('?') else {
        return full;
    };
    let query = query
        .split('&')
        .map(|pair| {
            let key = pair.split_once('=').map_or(pair, |(key, _)| key);
            let secret = url::form_urlencoded::parse(key.as_bytes())
                .next()
                .is_some_and(|(name, _)| {
                    SECRET_QUERY_KEYS
                        .iter()
                        .any(|secret| name.eq_ignore_ascii_case(secret))
                });
            if secret {
                format!("{key}=REDACTED")
            } else {
                pair.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{head}?{query}")
}

#[cfg(test)]
mod tests {
    use super::loggable_uri;
    use axum::http::Uri;

    fn redact(uri: &str) -> String {
        loggable_uri(&uri.parse::<Uri>().expect("valid uri"))
    }

    #[test]
    fn credential_query_values_never_reach_logs() {
        assert_eq!(
            redact("/ogc/wms?SERVICE=WMS&access_token=ovgsvc0123_secret&LAYERS=a"),
            "/ogc/wms?SERVICE=WMS&access_token=REDACTED&LAYERS=a"
        );
        for hostile in [
            "/x?access_token=ovgsvc0123_secret",
            "/x?ACCESS_TOKEN=ovgsvc0123_secret",
            "/x?access%5Ftoken=ovgsvc0123_secret",
            "/x?a=1&access_token=ovgsvc0123_secret&access_token=ovgsvc0123_secret",
            "/x?access_token=ovgsvc0123_secret%26more=1",
            "https://host/x?access_token=ovgsvc0123_secret",
        ] {
            let logged = redact(hostile);
            assert!(!logged.contains("secret"), "{hostile} -> {logged}");
            assert!(logged.contains("=REDACTED"), "{hostile} -> {logged}");
        }
        // A bare key with no value is still marked, so a stray `=` cannot smuggle it.
        assert_eq!(redact("/x?access_token"), "/x?access_token=REDACTED");
    }

    #[test]
    fn other_uris_are_logged_unchanged() {
        for plain in [
            "/api/v1/healthz",
            "/x?bbox=1,2,3,4&limit=10",
            "/x?token=abc&my_access_token_hint=1",
            "https://host:8443/x?a=b",
        ] {
            assert_eq!(redact(plain), plain);
        }
    }
}
