//! ADR-010 cloud multipart upload WRITE candidate (QA only, off by default).
//!
//! Every step: authenticate -> project guard -> CSRF (the transfers `prelude`), then short
//! ledger transactions. No database transaction is open during a provider call; after each
//! call the scope is reopened, so rights, project state and the session revision are
//! rechecked before the outcome is recorded.
//!
//! Provider mutations are fenced so each happens at most once and is never retried
//! automatically: create (`claim_create`), complete (`claim_complete`). An unknown outcome
//! leaves the session reserved and visible (`provider_outcome_unknown`); abort is refused
//! while a create or completion outcome is unknown, and bytes are released only after the
//! provider abort, ListParts returning NoSuchUpload and a HEAD proving the object absent.
//! Committed means "stored and
//! verified", never "published": catalog registration is a separate, later step.
//! Signed URLs are returned only by the part presign route and are never logged.

use ovg_storage::transfers::cloud_uploads::{
    create_attempted, BeginUpload, Begun, CloudUpload, DeclaredPart, UploadState,
};

use super::object_s3::{Operation, S3Client, S3Target, TenantKey, MAX_PRESIGN_SECONDS};
use super::{
    body, cloud_upload_wire, invalid, param, prelude, reopen, Fail, Params, Reply, TransferError,
};
use crate::catalog::ReadActor;
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

const DEFAULT_SESSION_SECONDS: i64 = 60 * 60;

/// Write candidate routes answer 404 unless explicitly enabled for QA.
pub(super) fn write_gate(config: &crate::config::AppConfig) -> Result<(), Fail> {
    if config.cloud_uploads_write_candidate {
        Ok(())
    } else {
        Err(TransferError::detail(404, "Not Found").into())
    }
}

fn target() -> Result<S3Target, TransferError> {
    S3Target::from_env().ok_or_else(|| {
        TransferError::coded(
            503,
            "CLOUD_STORAGE_NOT_CONFIGURED",
            "Cloud object storage is not configured.",
        )
    })?
}

// shortcut: one HTTP client per request; keep one in AppState once the routes leave candidate.
fn client() -> Result<S3Client, TransferError> {
    S3Client::new(target()?)
}

/// Publishing a committed object to a map layer belongs to the same QA-only candidate:
/// both cloud flags must be on (they are off by default).
pub(crate) fn publication_enabled(config: &crate::config::AppConfig) -> bool {
    config.cloud_uploads_candidate && config.cloud_uploads_write_candidate
}

/// The configured provider client, for version-pinned reads by the raster owner.
pub(crate) fn object_client() -> Result<S3Client, TransferError> {
    client()
}

fn outcome_unknown() -> TransferError {
    TransferError::coded(
        502,
        "CLOUD_PROVIDER_OUTCOME_UNKNOWN",
        "The storage provider did not confirm the result; the session stays reserved.",
    )
}

/// Only an explicit provider denial proves that nothing was created.
fn definitely_refused(error: &TransferError) -> bool {
    matches!(
        error,
        TransferError::Coded {
            code: "OBJECT_STORE_DENIED",
            ..
        }
    )
}

fn upload_id(params: &std::collections::HashMap<String, String>) -> Result<Uuid, Fail> {
    param(params, "upload_id").ok_or_else(invalid)
}

fn stored_key(scope_ids: (Uuid, Uuid), upload: &CloudUpload) -> Result<TenantKey, TransferError> {
    TenantKey::stored(scope_ids.0, scope_ids.1, &upload.object_key)
}

fn provider_id(upload: &CloudUpload) -> Result<&str, TransferError> {
    upload
        .provider_upload_id
        .as_deref()
        .ok_or_else(|| TransferError::internal("cloud upload has no provider upload ID"))
}

fn reply(status: StatusCode, upload: &CloudUpload) -> Reply {
    Ok((status, Json(cloud_upload_wire(upload))).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {
    idempotency_key: String,
    filename: String,
    parts: Vec<DeclaredPart>,
    ttl_seconds: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionBody {
    revision: i32,
}

/// Reserve quota (idempotent per actor + key), then create the provider upload once.
pub(super) async fn start_cloud_upload(
    State(state): State<AppState>,
    _: super::CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    write_gate(&state.config)?;
    super::human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    scope.authorize(true).await?;
    let input: StartBody = body(&raw)?;
    // Unconfigured storage must fail before anything is reserved.
    let client = client()?;
    let ids = (scope.organization_id(), scope.project_id());
    let id = Uuid::new_v4();
    // The user filename stays metadata; the object name is fixed so the key is always valid.
    let key = TenantKey::new(ids.0, ids.1, id, 1, "data")?;
    let begun = scope
        .cloud_upload_begin(&BeginUpload {
            id,
            idempotency_key: &input.idempotency_key,
            filename: &input.filename,
            object_key: key.as_str(),
            parts: &input.parts,
            ttl_seconds: input.ttl_seconds.unwrap_or(DEFAULT_SESSION_SECONDS),
        })
        .await?;
    scope.commit().await?;
    let (upload, status) = match begun {
        Begun::Created(upload) => (upload, StatusCode::CREATED),
        Begun::Replayed(upload) => (upload, StatusCode::OK),
    };
    if upload.state != UploadState::Pending {
        return reply(status, &upload);
    }
    if create_attempted(&upload) {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_OUTCOME_UNKNOWN",
            "The provider upload is being created or its outcome is unknown.",
        )
        .into());
    }

    let mut scope = reopen(&state, &auth, ids, true).await?;
    let claimed = scope.cloud_upload_claim_create(upload.id).await?;
    scope.commit().await?;
    let key = stored_key(ids, &claimed)?;
    match client.create_multipart(&key).await {
        Ok(provider_upload_id) => {
            let mut scope = reopen(&state, &auth, ids, true).await?;
            let started = scope
                .cloud_upload_started(claimed.id, claimed.revision, &provider_upload_id)
                .await?;
            scope.commit().await?;
            reply(status, &started)
        }
        Err(error) if definitely_refused(&error) => {
            let mut scope = reopen(&state, &auth, ids, true).await?;
            scope
                .cloud_upload_release_unstarted(claimed.id, claimed.revision)
                .await?;
            scope.commit().await?;
            Err(error.into())
        }
        Err(_) => Err(outcome_unknown().into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResumeBody {
    revision: i32,
    parts: Vec<DeclaredPart>,
}

/// Confirm that a re-selected file is exactly the planned one (every part size and checksum)
/// before its parts are sent again. Read-only: no reservation, transition or provider call.
pub(super) async fn verify_cloud_resume(
    State(state): State<AppState>,
    _: super::CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    write_gate(&state.config)?;
    super::human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let id = upload_id(&params)?;
    let input: ResumeBody = body(&raw)?;
    let upload = scope
        .cloud_upload_verify_resume(id, input.revision, &input.parts)
        .await?;
    drop(scope);
    reply(StatusCode::OK, &upload)
}

/// A short-lived URL for one declared part of the caller's own uploading session.
pub(super) async fn presign_cloud_part(
    State(state): State<AppState>,
    _: super::CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    write_gate(&state.config)?;
    super::human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    scope.authorize(true).await?;
    let id = upload_id(&params)?;
    let number: u32 = params
        .get("part_number")
        .and_then(|value| value.parse().ok())
        .ok_or_else(invalid)?;
    let ids = (scope.organization_id(), scope.project_id());
    let upload = scope.cloud_upload(id).await?;
    drop(scope);
    let now = ovg_core::Timestamp::now().timestamp();
    let seconds = presign_seconds(&upload, now)?;
    let part = upload
        .parts
        .iter()
        .find(|part| part.number == number)
        .ok_or_else(|| {
            TransferError::validation("INVALID_UPLOAD_PART", "Invalid multipart upload part.")
        })?;
    let request = target()?.presign(
        &Operation::UploadPart {
            upload_id: provider_id(&upload)?,
            part_number: part.number,
            content_length: part.size,
            checksum_sha256: &part.checksum_sha256,
        },
        &stored_key(ids, &upload)?,
        now,
        seconds,
    )?;
    let headers: Map<String, Value> = request
        .headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Value::String(value.clone())))
        .collect();
    let mut response = Json(json!({
        "method": request.method,
        "url": request.url,
        "headers": headers,
        "expires_in_seconds": seconds,
    }))
    .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// Uploading and unexpired only; the URL never outlives the session or `MAX_PRESIGN_SECONDS`.
fn presign_seconds(upload: &CloudUpload, now_unix: i64) -> Result<u32, TransferError> {
    if upload.state != UploadState::Uploading {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_CONFLICT",
            "Parts can only be uploaded while the session is uploading.",
        ));
    }
    let remaining = upload.expires_at.timestamp().saturating_sub(now_unix);
    if remaining <= 0 {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_EXPIRED",
            "The upload session expired; abort it to release its quota.",
        ));
    }
    Ok(u32::try_from(remaining.min(i64::from(MAX_PRESIGN_SECONDS))).unwrap_or(1))
}

/// Verify the parts read-only, then the single fenced completion, then commit the bytes.
pub(super) async fn complete_cloud_upload(
    State(state): State<AppState>,
    _: super::CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    write_gate(&state.config)?;
    super::human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    scope.authorize(true).await?;
    let id = upload_id(&params)?;
    let input: RevisionBody = body(&raw)?;
    let client = client()?;
    let ids = (scope.organization_id(), scope.project_id());
    let completing = scope
        .cloud_upload_claim_complete(id, input.revision)
        .await?;
    scope.commit().await?;
    let key = stored_key(ids, &completing)?;
    let provider = provider_id(&completing)?;
    let uploaded = match client.verify_parts(&key, provider, &completing.parts).await {
        Ok(uploaded) => uploaded,
        Err(error) => {
            // ListParts is read-only: nothing changed, so the session can be repaired.
            let mut scope = reopen(&state, &auth, ids, true).await?;
            scope
                .cloud_upload_complete_rejected(completing.id, completing.revision)
                .await?;
            scope.commit().await?;
            return Err(error.into());
        }
    };
    let head = match client
        .complete_verified(&key, provider, &uploaded, &completing.parts)
        .await
    {
        Ok(head) => head,
        Err(error) => {
            // Known outcomes: no object, or one not proven to hold the declared bytes.
            let known = matches!(
                error,
                TransferError::Coded {
                    code: "UPLOAD_INTEGRITY_FAILED" | "UPLOAD_INTEGRITY_UNPROVEN",
                    ..
                }
            );
            if !known || client.delete_object(&key).await.is_err() {
                // The completion request may have been applied: stay `completing`, never retry.
                return Err(outcome_unknown().into());
            }
            // Removed: back to `uploading`, where the user's abort releases the quota.
            let mut scope = reopen(&state, &auth, ids, true).await?;
            scope
                .cloud_upload_complete_rejected(completing.id, completing.revision)
                .await?;
            scope.commit().await?;
            return Err(error.into());
        }
    };
    let mut scope = reopen(&state, &auth, ids, true).await?;
    let committed = scope
        .cloud_upload_committed(
            completing.id,
            completing.revision,
            head.size,
            head.etag.as_deref(),
        )
        .await?;
    scope.commit().await?;
    reply(StatusCode::OK, &committed)
}

/// Abort only with a known provider outcome; release only after verified cleanup.
pub(super) async fn abort_cloud_upload(
    State(state): State<AppState>,
    _: super::CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    write_gate(&state.config)?;
    super::human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    scope.authorize(true).await?;
    let id = upload_id(&params)?;
    let input: RevisionBody = body(&raw)?;
    let ids = (scope.organization_id(), scope.project_id());
    let current = scope.cloud_upload(id).await?;
    let aborting = match current.state {
        UploadState::Released => return reply(StatusCode::OK, &current),
        // No provider upload can exist yet: release in this transaction.
        UploadState::Pending if !create_attempted(&current) => {
            let released = scope
                .cloud_upload_release_unstarted(id, input.revision)
                .await?;
            scope.commit().await?;
            return reply(StatusCode::OK, &released);
        }
        UploadState::Aborting => current,
        // Refuses unknown create/complete outcomes and stale revisions.
        _ => scope.cloud_upload_aborting(id, input.revision).await?,
    };
    let client = client()?;
    scope.commit().await?;
    let key = stored_key(ids, &aborting)?;
    // A user-requested abort (idempotent at the provider), never an automatic retry.
    if client
        .abort_multipart(&key, provider_id(&aborting)?)
        .await
        .is_err()
    {
        return Err(outcome_unknown().into());
    }
    client
        .verify_abort_cleanup(&key, provider_id(&aborting)?)
        .await?;
    let mut scope = reopen(&state, &auth, ids, true).await?;
    let released = scope
        .cloud_upload_released(aborting.id, aborting.revision)
        .await?;
    scope.commit().await?;
    reply(StatusCode::OK, &released)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload(state: UploadState, revision: i32, expires_in: i64) -> CloudUpload {
        let now = ovg_core::Timestamp::now();
        CloudUpload {
            id: Uuid::nil(),
            filename: "a.tif".into(),
            object_key: format!(
                "orgs/{}/projects/{}/artifacts/{}/v1/data",
                Uuid::nil().simple(),
                Uuid::nil().simple(),
                Uuid::nil().simple()
            ),
            parts: Vec::new(),
            total_bytes: 1,
            provider_upload_id: Some("u".into()),
            committed_etag: None,
            state,
            revision,
            expires_at: now + ovg_core::timestamp::Duration::seconds(expires_in),
            created_at: now,
        }
    }

    #[test]
    fn write_routes_are_off_unless_explicitly_enabled_for_qa() {
        let mut config = crate::config::AppConfig::default();
        assert!(!config.cloud_uploads_write_candidate);
        assert!(write_gate(&config).is_err());
        config.cloud_uploads_write_candidate = true;
        assert!(write_gate(&config).is_ok());
        use crate::config::cloud_write_candidate_enabled as enabled;
        assert!(enabled(Some("1"), Some("qa")));
        assert!(enabled(Some("1"), Some("test")));
        for (flag, environment) in [
            (Some("1"), Some("production")),
            (Some("1"), Some("Prod")),
            (Some("1"), None),
            (Some("true"), Some("qa")),
            (None, Some("qa")),
        ] {
            assert!(!enabled(flag, environment), "{flag:?} {environment:?}");
        }
    }

    #[test]
    fn presign_lifetime_is_bounded_by_state_session_and_ceiling() {
        let now = ovg_core::Timestamp::now().timestamp();
        let long = upload(UploadState::Uploading, 2, 3_600);
        assert_eq!(presign_seconds(&long, now).unwrap(), MAX_PRESIGN_SECONDS);
        let short = upload(UploadState::Uploading, 2, 30);
        assert!((1..=30).contains(&presign_seconds(&short, now).unwrap()));
        let expired = upload(UploadState::Uploading, 2, -1);
        assert!(matches!(
            presign_seconds(&expired, now),
            Err(TransferError::Coded {
                code: "CLOUD_UPLOAD_EXPIRED",
                ..
            })
        ));
        for state in [
            UploadState::Pending,
            UploadState::Completing,
            UploadState::Committed,
            UploadState::Aborting,
            UploadState::Released,
        ] {
            assert!(presign_seconds(&upload(state, 2, 3_600), now).is_err());
        }
    }

    #[test]
    fn only_an_explicit_denial_proves_nothing_was_created() {
        let coded = |code| TransferError::coded(502, code, "x");
        assert!(definitely_refused(&coded("OBJECT_STORE_DENIED")));
        for code in [
            "OBJECT_STORE_UNAVAILABLE",
            "OBJECT_STORE_ERROR",
            "UPLOAD_NOT_FOUND",
        ] {
            assert!(!definitely_refused(&coded(code)), "{code}");
        }
        assert!(!definitely_refused(&TransferError::internal("x")));
    }

    #[test]
    fn stored_keys_stay_inside_their_scope() {
        let session = upload(UploadState::Uploading, 2, 60);
        assert!(stored_key((Uuid::nil(), Uuid::nil()), &session).is_ok());
        assert!(stored_key((Uuid::from_u128(1), Uuid::nil()), &session).is_err());
        assert!(stored_key((Uuid::nil(), Uuid::from_u128(1)), &session).is_err());
    }

    #[test]
    fn requests_reject_unknown_fields() {
        assert!(serde_json::from_str::<RevisionBody>(r#"{"revision":2}"#).is_ok());
        assert!(serde_json::from_str::<RevisionBody>(r#"{"revision":2,"x":1}"#).is_err());
        assert!(serde_json::from_str::<ResumeBody>(r#"{"revision":2,"parts":[]}"#).is_ok());
        assert!(
            serde_json::from_str::<ResumeBody>(r#"{"revision":2,"parts":[],"filename":"a"}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<ResumeBody>(r#"{"revision":2}"#).is_err());
        assert!(serde_json::from_str::<StartBody>(
            r#"{"idempotency_key":"k","filename":"a","parts":[],"url":"x"}"#
        )
        .is_err());
    }
}
