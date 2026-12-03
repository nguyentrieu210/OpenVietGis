//! Provider proof entry point. The native Rust engine (`provider_native`) is
//! the only implementation: every outcome, including request targets the HTTP
//! client would re-encode (`provider_native::raw_target`), is final. Rust owns
//! the tenant transaction, session/CSRF and response lifecycle; the engine never
//! receives database credentials. UNVERIFIED (not compiled or run).

use crate::provider_native::Fail;
use axum::http::StatusCode;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

static SLOTS: Semaphore = Semaphore::const_new(4);
const REQUEST_MAX: usize = 128 * 1024;
type Failure = (StatusCode, Value);

/// The reference driver's input cap on `{"context":..,"viewport":..}`, counted
/// without cloning the context or building the request text.
fn within_request_limit(context: &Value, viewport: Option<&Value>) -> bool {
    struct Budget(usize);
    impl std::io::Write for Budget {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or(std::io::ErrorKind::WriteZero)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[derive(Serialize)]
    struct Request<'a> {
        context: &'a Value,
        viewport: Option<&'a Value>,
    }
    serde_json::to_writer(Budget(REQUEST_MAX), &Request { context, viewport }).is_ok()
}

fn unavailable() -> Failure {
    (
        StatusCode::BAD_GATEWAY,
        json!({
            "code": "PROVIDER_UNAVAILABLE",
            "message": "external provider response could not be verified",
            "details": {"availability": "unavailable"}
        }),
    )
}

/// Native Rust engine; validation, security and transport failures are final.
pub(crate) async fn prove(context: Arc<Value>, viewport: Option<Value>) -> Result<Value, Failure> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let permit = SLOTS.try_acquire().map_err(|_| unavailable())?;
    let profiles =
        std::env::var("OPENVIETGIS_EXTERNAL_PROVIDER_PROFILES").unwrap_or_else(|_| "[]".to_owned());
    if profiles.len() > 64 * 1024 {
        return Err(unavailable());
    }
    if !within_request_limit(&context, viewport.as_ref()) {
        return Err(unavailable());
    }
    // The slot stays held by the blocking task until it ends, even after a timeout.
    let task = tokio::task::spawn_blocking(move || {
        use crate::provider_native::{prove_with, transport};
        let _permit = permit;
        let session = transport::Session::default();
        let mut fetch =
            |url: &str, media, limit| transport::fetch_bytes(&session, url, media, limit);
        let mut range = |url: &str, first, last, etag: Option<&str>, total, timeout| {
            transport::fetch_range(&session, url, first, last, etag, total, timeout)
        };
        prove_with(
            &context,
            viewport.as_ref(),
            &profiles,
            &mut fetch,
            &mut range,
        )
    });
    match tokio::time::timeout_at(deadline, task)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?
    {
        Ok(body) => Ok(body),
        Err(Fail::Domain(status, body)) => Err((status, body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_engine_answers_without_any_interpreter() {
        // No operator profile configured: the native engine fails closed with
        // the reference error.
        let id = "8a5f1f5e-1d1e-4d55-9f3e-111111111111";
        let context = json!({
            "connection": {
                "id": id, "organization_id": id, "project_id": id, "allowlist_id": id,
                "name": "x", "protocol": "wms", "endpoint_url": "https://maps.example.org/wms",
                "layer_identifier": "a", "attribution": "b", "license_text": "c", "crs_codes": [4326],
                "capabilities": {}, "read_only": true, "cache_generation": 1, "lifecycle": "active",
                "created_by_actor_id": id, "created_at": "2026-12-02T00:00:00+00:00",
                "updated_at": "2026-12-02T00:00:00+00:00"
            },
            "allowlist": {
                "id": id, "organization_id": id, "hostname": "maps.example.org",
                "allowed_schemes": ["https"], "allowed_ports": [443], "secret_ref_name": null,
                "enabled": true, "created_by_actor_id": id, "created_at": "2026-12-02T00:00:00+00:00"
            }
        });
        if std::env::var_os("OPENVIETGIS_EXTERNAL_PROVIDER_PROFILES").is_some() {
            return;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (status, body) = runtime
            .block_on(prove(Arc::new(context), None))
            .unwrap_err();
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            body,
            json!({"code": "PROVIDER_DISABLED", "message": "no matching operator-approved provider profile",
                   "details": {"availability": "disabled"}})
        );
    }
}
