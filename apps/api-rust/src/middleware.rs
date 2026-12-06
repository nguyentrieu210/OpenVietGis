//! Request ID correlation and HTTP metrics middleware.

use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::FutureExt;
use ovg_core::AppError;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

/// Longest a handler may run: nginx `proxy_read_timeout` (infra/prod/nginx.conf). By then the
/// client has already been answered 504, so the work is dropped and its transaction rolls back.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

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
    let mut response = guarded(next.run(req), REQUEST_TIMEOUT, &req_id).await;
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

/// Run a handler so that a panic or a hang still answers with the JSON error envelope and the
/// request ID, instead of a dropped connection or a request that never ends.
async fn guarded(run: impl Future<Output = Response>, limit: Duration, req_id: &str) -> Response {
    let error = match tokio::time::timeout(limit, AssertUnwindSafe(run).catch_unwind()).await {
        Ok(Ok(response)) => return response,
        Ok(Err(_)) => AppError::internal("request handler panicked"),
        Err(_) => AppError::service_unavailable("REQUEST_TIMEOUT", "The request took too long."),
    };
    ApiError::new(error, Some(req_id.to_owned())).into_response()
}

/// Query keys that carry credentials (the OGC services refuse `access_token`; clients may still send it).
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
    use super::{guarded, loggable_uri};
    use axum::http::{StatusCode, Uri};
    use axum::response::{IntoResponse, Response};
    use std::time::Duration;

    async fn envelope(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn panics_and_hangs_answer_with_the_error_envelope() {
        let limit = Duration::from_millis(50);
        let ok = guarded(async { StatusCode::ACCEPTED.into_response() }, limit, "r1").await;
        assert_eq!(ok.status(), StatusCode::ACCEPTED);

        fn handler_bug() -> Response {
            panic!("handler bug")
        }
        let panicked = guarded(async { handler_bug() }, limit, "r2").await;
        assert_eq!(panicked.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = envelope(panicked).await.to_string();
        assert!(body.contains("r2"), "{body}");
        assert!(
            !body.contains("handler bug"),
            "panic text must not reach the client: {body}"
        );

        let hung = guarded(
            async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                StatusCode::OK.into_response()
            },
            limit,
            "r3",
        )
        .await;
        assert_eq!(hung.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = envelope(hung).await.to_string();
        assert!(
            body.contains("REQUEST_TIMEOUT") && body.contains("r3"),
            "{body}"
        );
    }

    fn redact(uri: &str) -> String {
        loggable_uri(&uri.parse::<Uri>().expect("valid uri"))
    }

    #[test]
    fn credential_query_values_never_reach_logs() {
        assert_eq!(
            redact("/ogc/wms?SERVICE=WMS&access_token=secret&LAYERS=a"),
            "/ogc/wms?SERVICE=WMS&access_token=REDACTED&LAYERS=a"
        );
        for hostile in [
            "/x?access_token=secret",
            "/x?ACCESS_TOKEN=secret",
            "/x?access%5Ftoken=secret",
            "/x?a=1&access_token=secret&access_token=secret",
            "/x?access_token=secret%26more=1",
            "https://host/x?access_token=secret",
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
