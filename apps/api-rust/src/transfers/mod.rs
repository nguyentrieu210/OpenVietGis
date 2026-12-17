//! E07 import/export and durable transfer job routes (R005), matching the FastAPI wire
//! in `apps/api/openvietgis_api/adapters/http/transfers.py`.
//!
//! Rust reads and writes GeoJSON, GeoPackage and Shapefile ZIP. Incoming
//! GeoPackage and Shapefile data are inspected in resource-limited child processes.
//! The API owns authorization, selection, CRS policy, revision pins and publication.

mod cloud;
pub(crate) mod codec;
pub(crate) mod geopackage;
pub(crate) mod inspection_file;
pub(crate) mod object_s3;
#[cfg(test)]
mod s3_qa;
pub(crate) mod shapefile;
pub(crate) mod store;

pub(crate) use cloud::{object_client, publication_enabled};

use std::collections::HashMap;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use ovg_core::timestamp::{Duration, Timestamp};
use ovg_storage::transfers::{
    now_micros, Asset, JobUpdate, NewArtifact, NewImportedSource, NewJob, TransferError,
    TransferScope,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use self::codec::{
    build_geojson_inspection, canonical_attribute, content_digest, detect_format, extent_value,
    fingerprint, is_ready, plan_export_mapping, push_geojson_feature, sanitize_filename,
    schema_digest, sorted_unique, Field, InspectOptions, Inspection, Mapping, SchemaField,
    Transform, GEOJSON_HEAD, GEOJSON_TAIL, MAX_TRANSFER_FEATURES, MAX_UPLOAD_BYTES,
};
use self::store::{Staged, Store};
use crate::catalog::ReadActor;
use crate::AppState;

/// Check ETL output with the exact Core import codec before offering it
/// for manual publication. No job, asset or source is created here.
pub(crate) fn verify_etl_roundtrip(
    geojson: &Value,
    expected: &Value,
    rows: &[Value],
) -> Result<(), ovg_core::AppError> {
    verify_vector_roundtrip(geojson, expected, rows, "Point")
}
pub(crate) fn verify_vector_roundtrip(
    geojson: &Value,
    expected: &Value,
    rows: &[Value],
    family: &str,
) -> Result<(), ovg_core::AppError> {
    let bad = || {
        ovg_core::AppError::validation(
            "ETL_SCHEMA_ROUNDTRIP_MISMATCH",
            "Core import would change field identity, type, nullability or value",
        )
    };
    let parsed = codec::parse_geojson(&serde_json::to_vec(geojson).map_err(|_| bad())?)
        .map_err(|_| bad())?;
    let expected = expected.as_array().ok_or_else(bad)?;
    if !parsed.findings.is_empty()
        || parsed.family != family
        || parsed.dims != "XY"
        || parsed.records.len() != rows.len()
        || parsed.fields.len() != expected.len()
    {
        return Err(bad());
    }
    for field in &parsed.fields {
        let f = expected
            .iter()
            .find(|f| f["field_id"] == field.source_name)
            .ok_or_else(bad)?;
        if field.field_id != field.source_name
            || f["type"] != field.field_type
            || f["nullable"] != field.nullable
        {
            return Err(bad());
        }
    }
    for ((r, want), feature) in parsed
        .records
        .iter()
        .zip(rows)
        .zip(geojson["features"].as_array().ok_or_else(bad)?)
    {
        let same_coordinates = if family == "Point" {
            r.geom.positions().next().map(|p| json!(p))
                == Some(feature["geometry"]["coordinates"].clone())
        } else if family == "LineString" {
            serde_json::from_value::<Vec<[f64; 2]>>(feature["geometry"]["coordinates"].clone())
                .is_ok_and(|coords| r.geom.positions().eq(coords))
        } else {
            false
        };
        if feature["id"].as_str() != Some(r.feature_id.as_str()) || !same_coordinates {
            return Err(bad());
        }
        for (field, value) in parsed.fields.iter().zip(&r.attrs) {
            let def = ovg_storage::editing::domain::FieldDef {
                field_id: field.field_id.clone(),
                field_type: field.field_type.into(),
                nullable: field.nullable,
                schema_revision: String::new(),
            };
            let got = ovg_storage::editing::domain::canonical_attribute(&def, value)
                .map_err(|_| bad())?;
            if want.get(&field.field_id) != Some(&got) {
                return Err(bad());
            }
        }
    }
    Ok(())
}

const PAGE_ROWS: i64 = 1000;
const FLUSH_BYTES: usize = 64 * 1024;
const MAX_BINARY_EXPORT_INPUT: usize = 32 * 1024 * 1024;
/// Multipart envelope allowance on top of the 25 MiB file limit.
const MULTIPART_SLACK: usize = 64 * 1024;

pub(crate) fn router() -> Router<AppState> {
    const P: &str = "/organizations/{organization_id}/projects/{project_id}";
    Router::new()
        .route(&format!("{P}/imports/upload"), post(upload_import_asset))
        .route(&format!("{P}/imports/inspect"), post(inspect_import_asset))
        .route(&format!("{P}/imports/confirm"), post(confirm_import))
        .route(&format!("{P}/exports/preview"), post(preview_export))
        .route(&format!("{P}/exports/confirm"), post(confirm_export))
        .route(&format!("{P}/jobs"), get(list_transfer_jobs))
        .route(&format!("{P}/jobs/{{job_id}}"), get(get_transfer_job))
        .route(
            &format!("{P}/jobs/{{job_id}}/cancel"),
            post(cancel_transfer_job),
        )
        .route(
            &format!("{P}/jobs/{{job_id}}/retry"),
            post(retry_transfer_job),
        )
        .route(
            &format!("{P}/jobs/{{job_id}}/retry-pinned"),
            post(retry_pinned_transfer_job),
        )
        .route(
            &format!("{P}/jobs/{{job_id}}/delegations"),
            get(list_import_delegations).post(prepare_import_delegation),
        )
        .route(
            &format!("{P}/jobs/{{job_id}}/delegations/{{grant_id}}/revoke"),
            post(revoke_import_delegation),
        )
        .route(
            &format!("{P}/artifacts/{{artifact_id}}"),
            get(get_derived_artifact),
        )
        .route(
            &format!("{P}/artifacts/{{artifact_id}}/download"),
            get(download_derived_artifact),
        )
        .route(&format!("{P}/cloud-storage/quota"), get(get_cloud_quota))
        .route(
            &format!("{P}/cloud-uploads"),
            get(list_cloud_uploads).post(cloud::start_cloud_upload),
        )
        .route(
            &format!("{P}/cloud-uploads/{{upload_id}}/resume"),
            post(cloud::verify_cloud_resume),
        )
        .route(
            &format!("{P}/cloud-uploads/{{upload_id}}"),
            get(get_cloud_upload),
        )
        .route(
            &format!("{P}/cloud-uploads/{{upload_id}}/parts/{{part_number}}/presign"),
            post(cloud::presign_cloud_part),
        )
        .route(
            &format!("{P}/cloud-uploads/{{upload_id}}/complete"),
            post(cloud::complete_cloud_upload),
        )
        .route(
            &format!("{P}/cloud-uploads/{{upload_id}}/abort"),
            post(cloud::abort_cloud_upload),
        )
}

// ----- ADR-010 cloud upload candidate (read-only; off unless explicitly enabled) -----

/// SPEC 103 SC-002: with every Cloud flag off, a Cloud route answers 404 before authentication.
/// Put it before `ReadActor`; each handler still checks its own flag for partial QA setups.
pub(crate) struct CloudFlags;

impl axum::extract::FromRequestParts<AppState> for CloudFlags {
    type Rejection = Fail;

    async fn from_request_parts(
        _: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Fail> {
        cloud_candidate(&state.config).map(|()| Self)
    }
}

/// The candidate routes answer 404 unless `OPENVIETGIS_CLOUD_UPLOADS_CANDIDATE=1`.
fn cloud_candidate(config: &crate::config::AppConfig) -> Result<(), Fail> {
    if config.cloud_uploads_candidate || config.cloud_uploads_write_candidate {
        Ok(())
    } else {
        Err(TransferError::detail(404, "Not Found").into())
    }
}

/// Organization byte quota; storage internals (bucket, keys, provider IDs) are never shown.
/// `enabled` means a quota is provisioned; `uploads_enabled` additionally requires the write
/// candidate and a configured store, so a client never offers an upload the server refuses.
fn cloud_quota_wire(quota: Option<(i64, i64, i64)>, writable: bool) -> Value {
    match quota {
        None => json!({
            "enabled": false, "uploads_enabled": false, "limit_bytes": null, "reserved_bytes": 0,
            "committed_bytes": 0, "available_bytes": 0
        }),
        Some((limit, reserved, committed)) => json!({
            "enabled": true,
            "uploads_enabled": writable,
            "limit_bytes": limit,
            "reserved_bytes": reserved,
            "committed_bytes": committed,
            "available_bytes": limit.saturating_sub(reserved).saturating_sub(committed).max(0),
        }),
    }
}

fn cloud_upload_wire(upload: &ovg_storage::transfers::cloud_uploads::CloudUpload) -> Value {
    cloud_summary_wire(&upload.into())
}

/// One session as clients see it: no object key, provider ID, ETag or part checksums.
fn cloud_summary_wire(upload: &ovg_storage::transfers::cloud_uploads::CloudUploadSummary) -> Value {
    json!({
        "id": upload.id,
        "filename": upload.filename,
        "state": upload.state.as_str(),
        "revision": upload.revision,
        "total_bytes": upload.total_bytes,
        "part_count": upload.part_count,
        // A provider create or completion was sent and its result is not recorded yet.
        "provider_outcome_unknown": upload.provider_outcome_unknown(),
        "expires_at": ovg_storage::transfers::iso(upload.expires_at),
        "created_at": ovg_storage::transfers::iso(upload.created_at),
    })
}

/// The caller's own sessions in this project, newest first. Read candidate only: works
/// without a quota row so stored or stuck sessions stay visible when uploads are off.
async fn list_cloud_uploads(
    State(state): State<AppState>,
    _: CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    Query(query): Query<HashMap<String, String>>,
) -> Reply {
    use ovg_storage::transfers::cloud_uploads::{ListCursor, DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT};
    cloud_candidate(&state.config)?;
    human_only(&auth)?;
    let limit = match query.get("limit") {
        None => DEFAULT_LIST_LIMIT,
        Some(raw) => raw
            .parse::<u32>()
            .ok()
            .filter(|limit| (1..=MAX_LIST_LIMIT).contains(limit))
            .ok_or_else(invalid)?,
    };
    let after = query
        .get("cursor")
        .map(String::as_str)
        .map(ListCursor::decode)
        .transpose()?;
    let mut scope = prelude(&state, &auth, &headers, &params, false).await?;
    let (items, next) = scope.cloud_upload_list(limit, after).await?;
    Ok(Json(json!({
        "items": items.iter().map(cloud_summary_wire).collect::<Vec<_>>(),
        "next_cursor": next.map(|cursor| cursor.encode()),
    }))
    .into_response())
}

async fn get_cloud_quota(
    State(state): State<AppState>,
    _: CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    cloud_candidate(&state.config)?;
    human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, false).await?;
    let quota = scope.cloud_quota().await?;
    let writable = scope.authorize(true).await.is_ok()
        && cloud::write_gate(&state.config).is_ok()
        && object_s3::S3Target::from_env().is_some_and(|target| target.is_ok());
    Ok(Json(cloud_quota_wire(quota, writable)).into_response())
}

async fn get_cloud_upload(
    State(state): State<AppState>,
    _: CloudFlags,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    cloud_candidate(&state.config)?;
    human_only(&auth)?;
    let mut scope = prelude(&state, &auth, &headers, &params, false).await?;
    let upload_id = param(&params, "upload_id").ok_or_else(invalid)?;
    let upload = scope.cloud_upload(upload_id).await?;
    Ok(Json(cloud_upload_wire(&upload)).into_response())
}

// ----- errors -----

pub(crate) struct Fail(TransferError);

impl From<TransferError> for Fail {
    fn from(error: TransferError) -> Self {
        Self(error)
    }
}

impl From<ovg_core::AppError> for Fail {
    fn from(error: ovg_core::AppError) -> Self {
        Self(error.into())
    }
}

/// The transfers error envelope, for other owners that read committed cloud objects.
pub(crate) fn transfer_error_response(error: TransferError) -> Response {
    Fail(error).into_response()
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let status =
            |code: u16| StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        match self.0 {
            TransferError::Coded {
                status: code,
                code: error_code,
                message,
            } => (
                status(code),
                Json(json!({"code": error_code, "message": message})),
            )
                .into_response(),
            TransferError::Detail {
                status: code,
                detail,
            } => (status(code), Json(json!({ "detail": detail }))).into_response(),
            TransferError::ReadOnly => (
                StatusCode::CONFLICT,
                Json(
                    json!({"code": "PROJECT_NOT_WRITABLE", "detail": "The project is read-only."}),
                ),
            )
                .into_response(),
            TransferError::InvalidRequest => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "detail": [{"loc": [], "msg": "invalid request payload", "type": "value_error"}]
                })),
            )
                .into_response(),
            TransferError::Internal(detail) => {
                tracing::error!(%detail, "transfer request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
            }
        }
    }
}

type Reply = Result<Response, Fail>;

fn invalid() -> Fail {
    Fail(TransferError::InvalidRequest)
}

// ----- request prelude: auth -> project guard -> CSRF -> validation -> authority -----

type Params = Path<HashMap<String, String>>;

fn param(params: &HashMap<String, String>, key: &str) -> Option<Uuid> {
    params.get(key).and_then(|v| Uuid::parse_str(v).ok())
}

fn csrf_valid(state: &AppState, auth: &ReadActor, headers: &HeaderMap) -> bool {
    auth.csrf_ok(state, headers)
}

async fn guard_scope<'a>(
    pool: &'a ovg_storage::DbPool,
    auth: &ReadActor,
    org: Uuid,
    project: Uuid,
    lock_update: bool,
) -> Result<TransferScope<'a>, TransferError> {
    match auth {
        ReadActor::Human(human) => {
            TransferScope::guard(
                pool,
                org,
                project,
                human.actor_id(),
                human.session_id(),
                lock_update,
            )
            .await
        }
        ReadActor::Bearer(raw) => {
            TransferScope::guard_bearer(pool, org, project, raw, lock_update).await
        }
    }
}

/// FastAPI order: authentication (extractor), `project_access_guard`, `require_csrf`.
async fn prelude<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
    post: bool,
) -> Result<TransferScope<'a>, Fail> {
    let scope = match (
        param(params, "organization_id"),
        param(params, "project_id"),
    ) {
        (Some(org), Some(project)) => {
            let pool = state
                .db_pool
                .as_ref()
                .ok_or_else(|| TransferError::detail(503, "database unavailable"))?;
            Some(guard_scope(pool, auth, org, project, post).await?)
        }
        _ => None,
    };
    if post && !csrf_valid(state, auth, headers) {
        return Err(TransferError::detail(403, "CSRF validation failed").into());
    }
    scope.ok_or_else(invalid)
}

async fn reopen<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    ids: Ids,
    write: bool,
) -> Result<TransferScope<'a>, TransferError> {
    let pool = state
        .db_pool
        .as_ref()
        .ok_or_else(|| TransferError::detail(503, "database unavailable"))?;
    let mut scope = guard_scope(pool, auth, ids.0, ids.1, write).await?;
    scope.authorize(write).await?;
    Ok(scope)
}

type Ids = (Uuid, Uuid);

fn body<T: DeserializeOwned>(bytes: &Bytes) -> Result<T, Fail> {
    serde_json::from_slice(bytes).map_err(|_| invalid())
}

fn hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn chars_between(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.chars().count())
}

/// Python `str.strip()` whitespace.
fn py_strip(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

async fn inspect_payload(
    asset: &Asset,
    payload: &[u8],
    opts: &InspectOptions<'_>,
) -> Result<Inspection, TransferError> {
    if asset.detected_format == "geojson" {
        return build_geojson_inspection(payload, opts);
    }
    let normalized = match opts.declared_encoding {
        Some(raw) => Some(codec::normalize_encoding(raw).ok_or_else(|| {
            TransferError::validation(
                "UNSUPPORTED_ENCODING",
                "Declared text encoding is not in the accepted encoding profile.",
            )
        })?),
        None => None,
    };
    let decoded = crate::field_worker::inspect_transfer_payload(
        &asset.detected_format,
        payload,
        opts.selected_member,
        opts.declared_source_crs,
        normalized,
    )
    .await
    .map_err(engine_error)?;
    codec::build_binary_inspection(decoded, &asset.detected_format, opts)
}

fn engine_error(error: crate::field_worker::WorkerError) -> TransferError {
    if error.status.is_server_error() {
        TransferError::detail(error.status.as_u16(), "Transfer format engine unavailable.")
    } else {
        TransferError::coded(error.status.as_u16(), error.code, error.message)
    }
}

fn too_large() -> TransferError {
    TransferError::coded(
        413,
        "UPLOAD_SIZE_EXCEEDED",
        format!("Uploaded file exceeds maximum allowed size of {MAX_UPLOAD_BYTES} bytes."),
    )
}

// ----- imports -----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportInspectBody {
    source_asset_id: Uuid,
    selected_member: Option<String>,
    declared_source_crs: Option<i64>,
    target_crs: Option<i64>,
    declared_encoding: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportConfirmBody {
    operation_id: Uuid,
    source_asset_id: Uuid,
    selected_member: String,
    source_name: String,
    layer_name: String,
    declared_source_crs: Option<i64>,
    target_crs: Option<i64>,
    declared_encoding: Option<String>,
    #[serde(default)]
    approved_conversions: Vec<String>,
    inspection_fingerprint: String,
    scheduled_at: Option<Timestamp>,
}

async fn upload_import_asset(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    request_body: Body,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let bytes = axum::body::to_bytes(request_body, MAX_UPLOAD_BYTES + MULTIPART_SLACK)
        .await
        .map_err(|_| too_large())?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let (filename, payload) = store::multipart_file(content_type, &bytes).ok_or_else(invalid)?;
    if payload.len() > MAX_UPLOAD_BYTES {
        return Err(too_large().into());
    }
    scope.authorize(true).await?;
    if payload.is_empty() {
        return Err(TransferError::validation("EMPTY_UPLOAD", "Uploaded file is empty.").into());
    }
    let raw_name = filename.filter(|n| !n.is_empty()).unwrap_or("upload.bin");
    // Other vector formats enter the GeoJSON path; the stored asset is the converted file.
    let converted;
    let mut source_file = None;
    let (payload, mut scope) = match ovg_formats::Format::sniff(payload, raw_name) {
        Some(source) => {
            source_file = Some(source_file_wire(source, payload));
            // End the transaction so its org/project row locks are not held while the
            // conversion waits for a worker slot; re-authorize before writing the asset.
            let ids = (scope.organization_id(), scope.project_id());
            scope.commit().await?;
            converted = crate::field_worker::convert_transfer_payload(source.extension(), payload)
                .await
                .map_err(engine_error)?;
            (
                converted.as_slice(),
                reopen(&state, &auth, ids, true).await?,
            )
        }
        None => (payload, scope),
    };
    let format = detect_format(payload)?;
    let asset_id = Uuid::new_v4();
    let storage_key = format!(
        "assets/{}/{}/{asset_id}.bin",
        scope.organization_id(),
        scope.project_id()
    );
    let store = Store::new(&state);
    let (sha256, byte_size) = store.put(&storage_key, payload).await?;
    let asset = Asset {
        id: asset_id,
        filename: sanitize_filename(raw_name, &format!("upload.{format}")),
        detected_format: format.to_string(),
        byte_size,
        sha256,
        storage_key: storage_key.clone(),
        uploaded_by_display: scope.display_name().to_string(),
        created_at: now_micros(),
    };
    let wire = scope.asset_wire(&asset);
    let persisted = match scope.create_source_asset(&asset).await {
        Ok(()) => scope.commit().await,
        Err(error) => Err(error),
    };
    if let Err(error) = persisted {
        store.delete(&storage_key).await;
        return Err(error.into());
    }
    let inspection = inspect_payload(
        &asset,
        payload,
        &inspect_options(&asset, None, None, None, None),
    )
    .await?;
    let mut reply = json!({"asset": wire, "inspection": inspection.wire});
    if let Some(source_file) = source_file {
        reply["source_file"] = source_file;
    }
    Ok((StatusCode::CREATED, Json(reply)).into_response())
}

/// SPEC 091: a converted upload stores GeoJSON, so the reply also pins the bytes the client sent.
fn source_file_wire(format: ovg_formats::Format, uploaded: &[u8]) -> Value {
    use sha2::{Digest, Sha256};
    json!({
        "format": format.extension(),
        "sha256": codec::hex(&Sha256::digest(uploaded)),
        "byte_size": uploaded.len(),
    })
}

fn inspect_options<'a>(
    asset: &'a Asset,
    selected_member: Option<&'a str>,
    declared_source_crs: Option<i64>,
    target_crs: Option<i64>,
    declared_encoding: Option<&'a str>,
) -> InspectOptions<'a> {
    InspectOptions {
        asset_id: asset.id,
        asset_sha256: &asset.sha256,
        selected_member,
        declared_source_crs,
        target_crs,
        declared_encoding,
    }
}

async fn load_asset(
    state: &AppState,
    scope: &mut TransferScope<'_>,
    id: Uuid,
    missing: &str,
) -> Result<(Asset, Vec<u8>), TransferError> {
    let asset = scope
        .get_source_asset(id)
        .await?
        .ok_or_else(|| TransferError::not_found(missing))?;
    let payload = Store::new(state)
        .read_verified(&asset.storage_key, &asset.sha256)
        .await?;
    Ok((asset, payload))
}

async fn inspect_import_asset(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let request: ImportInspectBody = body(&raw)?;
    scope.authorize(true).await?;
    let (asset, payload) = load_asset(
        &state,
        &mut scope,
        request.source_asset_id,
        "Source asset not found.",
    )
    .await?;
    let inspection = inspect_payload(
        &asset,
        &payload,
        &inspect_options(
            &asset,
            request.selected_member.as_deref(),
            request.declared_source_crs,
            request.target_crs,
            request.declared_encoding.as_deref(),
        ),
    )
    .await?;
    Ok(
        Json(json!({"asset": scope.asset_wire(&asset), "inspection": inspection.wire}))
            .into_response(),
    )
}

async fn confirm_import(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let request: ImportConfirmBody = body(&raw)?;
    if !chars_between(&request.selected_member, 1, 200)
        || !chars_between(&request.source_name, 1, 200)
        || !chars_between(&request.layer_name, 1, 200)
        || !hex64(&request.inspection_fingerprint)
    {
        return Err(invalid());
    }
    scope.authorize(true).await?;
    let ids = (scope.organization_id(), scope.project_id());
    let (asset, payload) = load_asset(
        &state,
        &mut scope,
        request.source_asset_id,
        "Source asset not found.",
    )
    .await?;
    let inspection = inspect_payload(
        &asset,
        &payload,
        &inspect_options(
            &asset,
            Some(&request.selected_member),
            request.declared_source_crs,
            request.target_crs,
            request.declared_encoding.as_deref(),
        ),
    )
    .await?;
    if inspection.fingerprint != request.inspection_fingerprint {
        return Err(TransferError::conflict(
            "STALE_INSPECTION",
            "Import inspection fingerprint does not match current asset or options.",
        )
        .into());
    }
    let source_name = py_strip(&request.source_name).to_string();
    let layer_name = py_strip(&request.layer_name).to_string();
    let approved = sorted_unique(&request.approved_conversions);
    let mut intent = json!({
        "inspection_fingerprint":inspection.fingerprint,"source_name":source_name,
        "layer_name":layer_name,"approved_conversions":approved,
    });
    if let Some(due) = request.scheduled_at {
        intent["scheduled_at"] = json!(due);
    }
    let request_fp = fingerprint(&intent);
    if let Some(existing) = scope.get_job_by_operation(request.operation_id).await? {
        if existing.request_fingerprint != request_fp {
            return Err(TransferError::conflict(
                "OPERATION_INTENT_CONFLICT",
                "This import operation_id was already used with a different request.",
            )
            .into());
        }
        return Ok(Json(existing.wire).into_response());
    }
    if !inspection.confirmable {
        let (code, message) = inspection
            .first_error
            .clone()
            .unwrap_or(("IMPORT_NOT_CONFIRMABLE", "Import validation failed.".into()));
        return Err(TransferError::validation(code, message).into());
    }
    let missing: Vec<&str> = inspection
        .conversions
        .iter()
        .filter(|c| c.requires_approval && !approved.iter().any(|a| a == c.code))
        .map(|c| c.code)
        .collect();
    if !missing.is_empty() {
        let mut missing = missing;
        missing.sort_unstable();
        missing.dedup();
        return Err(TransferError::validation(
            "UNAPPROVED_CONVERSION",
            format!(
                "Explicit approval required for conversions: {}.",
                missing.join(", ")
            ),
        )
        .into());
    }
    let now = now_micros();
    if request
        .scheduled_at
        .is_some_and(|d| d <= now || d > now + Duration::days(30))
    {
        return Err(TransferError::validation(
            "INVALID_IMPORT_SCHEDULE",
            "Schedule must be in the next 30 days.",
        )
        .into());
    }
    let deferred = request.scheduled_at.is_some();
    let job_id = Uuid::new_v4();
    scope
        .create_job(&NewJob {
            id: job_id,
            operation_id: request.operation_id,
            kind: "import",
            request_fingerprint: request_fp,
            source_asset_id: Some(asset.id),
            target_source_id: None,
            target_layer_id: None,
            source_content_revision: None,
            source_schema_revision: None,
            options: json!({
                "selected_member": request.selected_member,
                "source_name": source_name,
                "layer_name": layer_name,
                "declared_source_crs": request.declared_source_crs,
                "target_crs": inspection.target_crs,
                "declared_encoding": inspection.resolved_encoding,
                "approved_conversions": approved,
                "scheduled_at":request.scheduled_at,
            }),
            inspection_report: inspection.wire.clone(),
            created_at: now,
            deferred,
        })
        .await?;
    if deferred {
        let job = scope
            .get_job(job_id, false)
            .await?
            .ok_or_else(|| TransferError::internal("queued job missing"))?;
        scope.commit().await?;
        return Ok(Json(job.wire).into_response());
    }
    scope.record_attempt(job_id, 1, now).await?;
    scope.commit().await?;
    let job = execute_import(
        &state,
        &auth,
        ids,
        job_id,
        1,
        &asset,
        inspection,
        &source_name,
        &layer_name,
    )
    .await?;
    Ok(Json(job).into_response())
}

/// Record the failed attempt like `_execute_*_attempt` and return the original error.
async fn fail_job(
    state: &AppState,
    auth: &ReadActor,
    ids: Ids,
    job_id: Uuid,
    attempt: i32,
    error: TransferError,
    interrupted: (&'static str, &'static str),
) -> Fail {
    let update = match &error {
        TransferError::Coded { code, message, .. } => JobUpdate {
            status: "failed",
            error_code: Some(*code),
            error_message: Some(message.chars().take(500).collect()),
            completed_at: Some(now_micros()),
            ..JobUpdate::default()
        },
        _ => JobUpdate {
            status: "recoverable_failed",
            error_code: Some(interrupted.0),
            error_message: Some(interrupted.1.to_string()),
            ..JobUpdate::default()
        },
    };
    let recorded = async {
        let mut scope = reopen(state, auth, ids, false).await?;
        if scope.is_current_attempt(job_id, attempt).await? {
            scope.update_job(job_id, update).await?;
        }
        scope.commit().await
    }
    .await;
    match recorded {
        Ok(()) => Fail(error),
        Err(update_error) => {
            tracing::error!(?error, "transfer failure could not be recorded");
            Fail(update_error)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_import(
    state: &AppState,
    auth: &ReadActor,
    ids: Ids,
    job_id: Uuid,
    attempt: i32,
    asset: &Asset,
    inspection: Inspection,
    source_name: &str,
    layer_name: &str,
) -> Result<Value, Fail> {
    match run_import(
        state,
        auth,
        ids,
        job_id,
        attempt,
        asset,
        inspection,
        source_name,
        layer_name,
    )
    .await
    {
        Ok(job) => Ok(job),
        Err(error) => Err(fail_job(
            state,
            auth,
            ids,
            job_id,
            attempt,
            error,
            (
                "IMPORT_EXECUTION_INTERRUPTED",
                "Import execution did not complete; retry with fresh authorization.",
            ),
        )
        .await),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_import(
    state: &AppState,
    auth: &ReadActor,
    ids: Ids,
    job_id: Uuid,
    attempt: i32,
    asset: &Asset,
    inspection: Inspection,
    source_name: &str,
    layer_name: &str,
) -> Result<Value, TransferError> {
    let spatial = || TransferError::internal("imported value failed spatial domain validation");
    let target = inspection
        .target_crs
        .and_then(|t| i32::try_from(t).ok())
        .ok_or_else(|| TransferError::internal("confirmed import has no target CRS"))?;
    let source_crs = inspection.wire["resolved_source_crs"]
        .as_i64()
        .and_then(|code| i32::try_from(code).ok())
        .ok_or_else(|| TransferError::internal("confirmed import has no source CRS"))?;
    let member = inspection.selected_member.clone().unwrap_or_default();
    let parsed = inspection
        .parsed
        .as_ref()
        .ok_or_else(|| TransferError::internal("confirmed import has no parsed member"))?;
    if let Some(finding) = parsed.findings.first() {
        return Err(TransferError::validation(
            finding.code,
            finding.message.clone(),
        ));
    }
    if parsed.records.len() > MAX_TRANSFER_FEATURES {
        return Err(TransferError::coded(
            413,
            "FEATURE_LIMIT_EXCEEDED",
            format!("Feature count exceeds limit of {MAX_TRANSFER_FEATURES}."),
        ));
    }
    let family = parsed.family;
    let mut scope = reopen(state, auth, ids, true).await?;
    if !scope.is_current_attempt(job_id, attempt).await? {
        return Err(TransferError::conflict(
            "IMPORT_ATTEMPT_SUPERSEDED",
            "Import attempt is no longer active.",
        ));
    }
    for (index, record) in parsed.records.iter().enumerate() {
        if !is_ready(&record.geom, Some(family), source_crs, false) {
            return Err(TransferError::validation(
                "INVALID_GEOMETRY",
                format!("Feature at index {index} failed geometry validation."),
            ));
        }
    }
    let transform = Transform::resolve(source_crs, target).map_err(|_| {
        TransferError::validation(
            "UNSUPPORTED_TRANSFORMATION",
            format!("No approved transformation from EPSG:{source_crs} to EPSG:{target}."),
        )
    })?;
    let steps = transform.as_ref().map_or(&[][..], |t| t.steps.as_slice());
    let mut geometries = Vec::with_capacity(parsed.records.len());
    for (batch, chunk) in parsed.records.chunks(2000).enumerate() {
        let wkts: Vec<String> = chunk.iter().map(|r| r.geom.wkt()).collect();
        let rows = scope.check_and_transform(&wkts, source_crs, steps).await?;
        if rows.len() != chunk.len() {
            return Err(TransferError::internal("geometry batch size mismatch"));
        }
        for (offset, ((empty, row), record)) in rows.iter().zip(chunk).enumerate() {
            if *empty || !row.valid {
                return Err(TransferError::validation(
                    "INVALID_GEOMETRY",
                    format!(
                        "Feature at index {} failed PostGIS ST_IsValid.",
                        batch * 2000 + offset
                    ),
                ));
            }
            geometries.push(match &transform {
                None => record.geom.clone(),
                Some(t) => t.apply(&record.geom, family, &row.wkb, &row.step_valid)?,
            });
        }
    }

    let fields: Vec<Field> = parsed
        .fields
        .iter()
        .map(|f| {
            let name = py_strip(&f.name).to_string();
            if !chars_between(&name, 1, 200) || name.contains('\0') {
                return Err(spatial());
            }
            Ok(Field { name, ..f.clone() })
        })
        .collect::<Result<_, _>>()?;
    let mut features = Vec::with_capacity(geometries.len());
    let mut bounds: Option<[f64; 4]> = None;
    for (record, geom) in parsed.records.iter().zip(geometries) {
        if !is_ready(&geom, Some(family), target, true) {
            return Err(spatial());
        }
        let mut attrs = Map::new();
        for (field, value) in fields.iter().zip(&record.attrs) {
            attrs.insert(
                field.field_id.clone(),
                canonical_attribute(field, value).ok_or_else(spatial)?,
            );
        }
        for [x, y] in geom.positions() {
            bounds = Some(match bounds {
                None => [x, y, x, y],
                Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
            });
        }
        features.push((record.feature_id.clone(), attrs, geom));
    }
    let schema_revision = schema_digest(&fields, family);
    let content_revision = content_digest(&fields, &features, source_crs, target, family);
    let source_id = Uuid::new_v4();
    let layer_id = Uuid::new_v4();
    let short = |id: Uuid| id.simple().to_string()[..12].to_string();
    let result_report = json!({
        "asset_id": asset.id.to_string(),
        "asset_sha256": asset.sha256,
        "format": asset.detected_format,
        "selected_member": member,
        "source_id": source_id.to_string(),
        "layer_id": layer_id.to_string(),
        "content_revision": content_revision,
        "schema_revision": schema_revision,
        "feature_count": features.len(),
        "source_crs": source_crs,
        "stored_crs": target,
        "transformation_operation_id": transform.as_ref().map(|t| t.operation_id),
        "transformation": transform.as_ref().map(|t| t.provenance.clone()),
        "encoding": inspection.resolved_encoding,
    });
    let field_rows = Value::Array(
        fields
            .iter()
            .map(|f| {
                json!({
                    "field_id": f.field_id,
                    "name": f.name,
                    "ordinal": f.ordinal,
                    "type": f.field_type,
                    "nullable": f.nullable,
                })
            })
            .collect(),
    );
    let feature_rows: Vec<Value> = features
        .iter()
        .map(|(id, attrs, geom)| {
            json!({
                "feature_id": id,
                "attributes": attrs,
                "wkt": geom.wkt(),
                "geometry_state": "present",
            })
        })
        .collect();
    let source = NewImportedSource {
        id: source_id,
        name: source_name.to_string(),
        reference_key: format!("imp_{}_{}", short(asset.id), short(source_id)),
        fixture_version: format!("{}:{member}", asset.detected_format)
            .chars()
            .take(100)
            .collect(),
        manifest_digest: asset.sha256.clone(),
        source_crs,
        stored_crs: target,
        geometry_family: family,
        feature_count: i64::try_from(features.len()).unwrap_or(i64::MAX),
        extent: bounds.map(|b| extent_value(b, target)),
        content_revision,
        schema_revision,
        created_at: now_micros(),
    };
    if source_name.is_empty() || layer_name.is_empty() {
        return Err(spatial());
    }
    let job = scope
        .publish_imported_source(
            job_id,
            attempt,
            asset.id,
            &source,
            &field_rows,
            &feature_rows,
            layer_id,
            layer_name,
            result_report,
        )
        .await?;
    scope.commit().await?;
    Ok(job.wire)
}

// ----- exports -----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportPreviewBody {
    layer_id: Uuid,
    content_revision: String,
    schema_revision: String,
    output_format: String,
    output_crs: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportConfirmBody {
    operation_id: Uuid,
    layer_id: Uuid,
    content_revision: String,
    schema_revision: String,
    output_format: String,
    output_crs: i64,
    #[serde(default)]
    approved_disclosures: Vec<String>,
    preview_fingerprint: String,
}

fn valid_export(content: &str, schema: &str, format: &str) -> bool {
    hex64(content) && hex64(schema) && matches!(format, "geopackage" | "geojson" | "shapefile_zip")
}

struct Preview {
    wire: Value,
    fingerprint: String,
    source_id: Uuid,
    required_approvals: Vec<&'static str>,
    mappings: Vec<Mapping>,
    operation_id: Option<&'static str>,
}

async fn build_preview(
    scope: &mut TransferScope<'_>,
    layer_id: Uuid,
    content: &str,
    schema: &str,
    format: &str,
    output_crs: i64,
) -> Result<Preview, TransferError> {
    let source = scope
        .load_export_source(layer_id, content, schema, false)
        .await?;
    let stored = source.stored_crs.ok_or_else(|| {
        TransferError::validation("MISSING_CRS", "Source has no verified stored CRS.")
    })?;
    if format != "geojson" && source.feature_count > MAX_TRANSFER_FEATURES as i64 {
        return Err(TransferError::coded(
            413,
            "FEATURE_LIMIT_EXCEEDED",
            "Binary export supports up to 50000 features.",
        ));
    }
    let fields: Vec<SchemaField<'_>> = source
        .fields
        .iter()
        .map(|f| (f.field_id.as_str(), f.name.as_str(), f.field_type.as_str()))
        .collect();
    let (mappings, disclosures, operation_id) = plan_export_mapping(
        &fields,
        format,
        stored,
        i32::try_from(output_crs).unwrap_or(0),
        source.has_long_text,
    )
    .map_err(|message| TransferError::validation("UNSUPPORTED_EXPORT_PROFILE", message))?;
    let codes: Vec<&str> = disclosures.iter().map(|d| d.code).collect();
    let fp = fingerprint(&json!({
        "kind": "export",
        "layer_id": layer_id.to_string(),
        "source_id": source.source_id.to_string(),
        "content_revision": content,
        "schema_revision": schema,
        "output_format": format,
        "output_crs": output_crs,
        "disclosures": codes,
    }));
    let wire = json!({
        "layer_id": layer_id,
        "source_id": source.source_id,
        "content_revision": content,
        "schema_revision": schema,
        "output_format": format,
        "source_crs": stored,
        "output_crs": output_crs,
        "transformation_operation_id": operation_id,
        "feature_count": source.feature_count,
        "geometry_family": source.geometry_family,
        "field_mappings": mappings.iter().map(Mapping::wire).collect::<Vec<_>>(),
        "disclosures": disclosures.iter().map(codec::Conversion::wire).collect::<Vec<_>>(),
        "confirmable": true,
        "preview_fingerprint": fp,
    });
    Ok(Preview {
        wire,
        fingerprint: fp,
        source_id: source.source_id,
        required_approvals: disclosures
            .iter()
            .filter(|d| d.requires_approval)
            .map(|d| d.code)
            .collect(),
        mappings,
        operation_id,
    })
}

async fn preview_export(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let request: ExportPreviewBody = body(&raw)?;
    if !valid_export(
        &request.content_revision,
        &request.schema_revision,
        &request.output_format,
    ) {
        return Err(invalid());
    }
    scope.authorize(false).await?;
    let preview = build_preview(
        &mut scope,
        request.layer_id,
        &request.content_revision,
        &request.schema_revision,
        &request.output_format,
        request.output_crs,
    )
    .await?;
    Ok(Json(preview.wire).into_response())
}

async fn confirm_export(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, true).await?;
    let request: ExportConfirmBody = body(&raw)?;
    if !valid_export(
        &request.content_revision,
        &request.schema_revision,
        &request.output_format,
    ) || !hex64(&request.preview_fingerprint)
    {
        return Err(invalid());
    }
    scope.authorize(false).await?;
    let ids = (scope.organization_id(), scope.project_id());
    let preview = build_preview(
        &mut scope,
        request.layer_id,
        &request.content_revision,
        &request.schema_revision,
        &request.output_format,
        request.output_crs,
    )
    .await?;
    if preview.fingerprint != request.preview_fingerprint {
        return Err(TransferError::conflict(
            "STALE_PREVIEW",
            "Export preview fingerprint does not match current revision or options.",
        )
        .into());
    }
    let approved = sorted_unique(&request.approved_disclosures);
    let request_fp = fingerprint(&json!({
        "preview_fingerprint": preview.fingerprint,
        "approved_disclosures": approved,
    }));
    if let Some(existing) = scope.get_job_by_operation(request.operation_id).await? {
        if existing.request_fingerprint != request_fp {
            return Err(TransferError::conflict(
                "OPERATION_INTENT_CONFLICT",
                "This export operation_id was already used with a different request.",
            )
            .into());
        }
        return Ok(Json(existing.wire).into_response());
    }
    let mut missing: Vec<&str> = preview
        .required_approvals
        .iter()
        .copied()
        .filter(|code| !approved.iter().any(|a| a.as_str() == *code))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    if !missing.is_empty() {
        return Err(TransferError::validation(
            "UNAPPROVED_LOSS",
            format!(
                "Explicit approval required for export differences: {}.",
                missing.join(", ")
            ),
        )
        .into());
    }
    let job_id = Uuid::new_v4();
    let now = now_micros();
    scope
        .create_job(&NewJob {
            id: job_id,
            operation_id: request.operation_id,
            kind: "export",
            request_fingerprint: request_fp,
            source_asset_id: None,
            target_source_id: Some(preview.source_id),
            target_layer_id: Some(request.layer_id),
            source_content_revision: Some(request.content_revision.clone()),
            source_schema_revision: Some(request.schema_revision.clone()),
            options: json!({
                "output_format": request.output_format,
                "output_crs": request.output_crs,
                "approved_disclosures": approved,
            }),
            inspection_report: preview.wire.clone(),
            created_at: now,
            deferred: false,
        })
        .await?;
    scope.record_attempt(job_id, 1, now).await?;
    scope.commit().await?;
    match run_export(&state, &auth, ids, job_id, &request, &preview, &approved).await {
        Ok(job) => Ok(Json(job).into_response()),
        Err(error) => Err(fail_job(
            &state,
            &auth,
            ids,
            job_id,
            1,
            error,
            (
                "EXPORT_EXECUTION_INTERRUPTED",
                "Export did not complete; retry with fresh authorization.",
            ),
        )
        .await),
    }
}

async fn run_export(
    state: &AppState,
    auth: &ReadActor,
    ids: Ids,
    job_id: Uuid,
    request: &ExportConfirmBody,
    preview: &Preview,
    approved: &[String],
) -> Result<Value, TransferError> {
    let mut scope = reopen(state, auth, ids, false).await?;
    let (content, schema) = (&request.content_revision, &request.schema_revision);
    let source = scope
        .load_export_source(request.layer_id, content, schema, true)
        .await?;
    let stored = source
        .stored_crs
        .ok_or_else(|| TransferError::internal("export source lost its CRS"))?;
    let output_crs = i32::try_from(request.output_crs)
        .map_err(|_| TransferError::internal("export CRS outside range"))?;
    let transform = Transform::resolve(stored, output_crs).map_err(|_| {
        TransferError::validation(
            "UNSUPPORTED_TRANSFORMATION",
            format!("No approved transformation from EPSG:{stored} to EPSG:{output_crs}."),
        )
    })?;
    let artifact_id = Uuid::new_v4();
    let (format, ext, content_type) = match request.output_format.as_str() {
        "geojson" => ("geojson", "geojson", "application/geo+json"),
        "geopackage" => ("geopackage", "gpkg", "application/geopackage+sqlite3"),
        "shapefile_zip" => ("shapefile_zip", "zip", "application/zip"),
        _ => return Err(TransferError::InvalidRequest),
    };
    let storage_key = format!("artifacts/{}/{}/{artifact_id}.{ext}", ids.0, ids.1);
    let store = Store::new(state);
    let (null_counts, sha256, byte_size) = if format == "geojson" {
        let mut staged = store.stage(&storage_key).await?;
        let streamed = stream_export_rows(
            &mut scope,
            &source,
            content,
            schema,
            transform.as_ref(),
            &preview.mappings,
            ExportTarget::GeoJson(&mut staged),
        )
        .await;
        let counts = match streamed {
            Ok(counts) => counts,
            Err(error) => {
                staged.abort().await;
                return Err(error);
            }
        };
        let (digest, size) = staged.finish().await?;
        (counts, digest, size)
    } else {
        if source.feature_count > MAX_TRANSFER_FEATURES as i64 {
            return Err(TransferError::coded(
                413,
                "FEATURE_LIMIT_EXCEEDED",
                format!("Feature count exceeds limit of {MAX_TRANSFER_FEATURES}."),
            ));
        }
        let mut rows = Vec::new();
        let counts = stream_export_rows(
            &mut scope,
            &source,
            content,
            schema,
            transform.as_ref(),
            &preview.mappings,
            ExportTarget::Binary(&mut rows),
        )
        .await?;
        let mappings: Vec<Value> = preview.mappings.iter().map(Mapping::wire).collect();
        let bytes = crate::field_worker::build_transfer_artifact(
            format,
            &source.layer_name,
            output_crs,
            &source.geometry_family,
            mappings,
            rows,
        )
        .await
        .map_err(|error| {
            if error.status.is_server_error() {
                TransferError::detail(error.status.as_u16(), "Transfer format engine unavailable.")
            } else {
                TransferError::validation("TRANSFER_FORMAT_FAILED", error.message)
            }
        })?;
        let (digest, size) = store.put(&storage_key, &bytes).await?;
        (counts, digest, size)
    };
    let published = async {
        let done_at = now_micros();
        let count = source.feature_count;
        let comparison_report = json!({
            "source_id": source.source_id.to_string(),
            "layer_id": request.layer_id.to_string(),
            "source_content_revision": content,
            "source_schema_revision": schema,
            "output_format": format,
            "source_crs": stored,
            "output_crs": output_crs,
            "transformation_operation_id": preview.operation_id,
            "transformation": transform.as_ref().map(|t| t.provenance.clone()),
            "expected_feature_count": count,
            "exported_feature_count": count,
            "geometry_family": source.geometry_family,
            "field_mappings": preview.mappings.iter().map(Mapping::wire).collect::<Vec<_>>(),
            "approved_disclosures": approved,
            "lossless_profile": format == "geopackage",
            "null_counts_by_field": null_counts,
            "artifact_sha256": sha256,
            "artifact_byte_size": byte_size,
            "independent_reader_verified": false,
            "note": "Exact revision exported; run independent GIS reader check for external verification.",
        });
        let artifact = NewArtifact {
            id: artifact_id,
            job_id,
            source_id: source.source_id,
            layer_id: request.layer_id,
            content_revision: content.clone(),
            schema_revision: schema.clone(),
            output_format: format,
            output_crs,
            filename: format!(
                "{}-{}.{ext}",
                sanitize_filename(&source.layer_name, "export"),
                &content[..8]
            ),
            content_type,
            byte_size,
            sha256: sha256.clone(),
            storage_key: storage_key.clone(),
            comparison_report: comparison_report.clone(),
            created_at: done_at,
            expires_at: done_at + Duration::hours(24),
        };
        let job = scope.publish_export_artifact(&artifact, comparison_report).await?;
        Ok::<Value, TransferError>(job.wire)
    }
    .await;
    let job = match published {
        Ok(job) => job,
        Err(error) => {
            store.delete(&storage_key).await;
            return Err(error);
        }
    };
    // After COMMIT starts, the durable row may already reference the file.
    scope.commit().await?;
    Ok(job)
}

enum ExportTarget<'a> {
    GeoJson(&'a mut Staged),
    Binary(&'a mut Vec<Value>),
}

/// Read and validate revision-pinned pages for both streaming and binary exports.
async fn stream_export_rows(
    scope: &mut TransferScope<'_>,
    source: &ovg_storage::transfers::ExportSource,
    content: &str,
    schema: &str,
    transform: Option<&Transform>,
    mappings: &[Mapping],
    mut target: ExportTarget<'_>,
) -> Result<Map<String, Value>, TransferError> {
    let stored = source.stored_crs.unwrap_or_default();
    let family = source.geometry_family.as_str();
    let steps = transform.map_or(&[][..], |t| t.steps.as_slice());
    let mut nulls = vec![0_i64; source.fields.len()];
    let mut buffer = String::from(GEOJSON_HEAD);
    let mut binary_bytes = 0_usize;
    let mut after: Option<String> = None;
    let mut index: i64 = 0;
    loop {
        let rows = scope
            .fetch_export_rows(
                source.source_id,
                content,
                schema,
                steps,
                after.as_deref(),
                PAGE_ROWS,
            )
            .await?;
        for row in &rows {
            let native = match (&row.geometry.wkb[0], row.native_srid) {
                (Some(bytes), Some(_)) if row.present && row.geometry.valid => {
                    codec::decode_wkb(bytes)
                }
                _ => None,
            }
            .ok_or_else(|| TransferError::internal("ready feature has invalid native geometry"))?;
            if row.native_srid != Some(stored) || !is_ready(&native, Some(family), stored, false) {
                return Err(TransferError::validation(
                    "INVALID_GEOMETRY",
                    format!("Feature at index {index} failed geometry validation."),
                ));
            }
            let geom = match transform {
                None => native,
                Some(t) => t.apply(&native, family, &row.geometry.wkb, &row.geometry.step_valid)?,
            };
            match &mut target {
                ExportTarget::GeoJson(_) => {
                    if index > 0 {
                        buffer.push_str(", ");
                    }
                    push_geojson_feature(
                        &mut buffer,
                        &row.feature_id,
                        &geom,
                        mappings,
                        &row.attributes,
                    )?;
                }
                ExportTarget::Binary(records) => {
                    let record = json!({
                        "feature_id": row.feature_id,
                        "properties": row.attributes,
                        "geometry": {"type": geom.family(), "coordinates": geom.coordinates_value()},
                    });
                    let encoded = serde_json::to_vec(&record)
                        .map_err(|_| TransferError::internal("cannot encode format input"))?;
                    binary_bytes = binary_bytes.saturating_add(encoded.len() + 1);
                    if binary_bytes > MAX_BINARY_EXPORT_INPUT {
                        return Err(TransferError::coded(
                            413,
                            "EXPORT_SIZE_EXCEEDED",
                            "Binary export exceeds the safe format-engine input limit.",
                        ));
                    }
                    records.push(record);
                }
            }
            for (count, field) in nulls.iter_mut().zip(&source.fields) {
                if row
                    .attributes
                    .get(&field.field_id)
                    .is_none_or(Value::is_null)
                {
                    *count += 1;
                }
            }
            index += 1;
            if let ExportTarget::GeoJson(staged) = &mut target {
                if buffer.len() >= FLUSH_BYTES {
                    staged.write(buffer.as_bytes()).await?;
                    buffer.clear();
                }
            }
        }
        if rows.len() < usize::try_from(PAGE_ROWS).unwrap_or(usize::MAX) {
            break;
        }
        after = rows.last().map(|r| r.feature_id.clone());
    }
    if let ExportTarget::GeoJson(staged) = &mut target {
        buffer.push_str(GEOJSON_TAIL);
        staged.write(buffer.as_bytes()).await?;
    }
    if index != source.feature_count {
        return Err(TransferError::internal(
            "pinned feature count changed during export",
        ));
    }
    Ok(source
        .fields
        .iter()
        .zip(nulls)
        .map(|(f, n)| (f.field_id.clone(), Value::from(n)))
        .collect())
}

// ----- jobs and artifacts -----

async fn list_transfer_jobs(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    Query(query): Query<HashMap<String, String>>,
) -> Reply {
    let mut scope = prelude(&state, &auth, &headers, &params, false).await?;
    let limit = match query.get("limit") {
        None => 50,
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|l| (1..=100).contains(l))
            .ok_or_else(invalid)?,
    };
    scope.authorize(false).await?;
    let items = match query.get("filter").map(String::as_str) {
        None | Some("all") => scope.list_jobs(limit).await?,
        Some("pending_imports") => scope.list_pending_imports(limit).await?,
        Some("dispatchable_imports") => {
            scope.list_dispatchable_imports(limit, now_micros()).await?
        }
        _ => return Err(invalid()),
    };
    Ok(Json(json!({ "items": items })).into_response())
}

async fn job_prelude<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
    post: bool,
) -> Result<(TransferScope<'a>, ovg_storage::transfers::Job), Fail> {
    let mut scope = prelude(state, auth, headers, params, post).await?;
    let job_id = param(params, "job_id").ok_or_else(invalid)?;
    scope.authorize(false).await?;
    let job = scope
        .get_job(job_id, post)
        .await?
        .ok_or_else(|| TransferError::not_found("Transfer job not found."))?;
    if post && job.kind == "import" {
        scope.authorize(true).await?;
    }
    Ok((scope, job))
}

async fn get_transfer_job(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (_scope, job) = job_prelude(&state, &auth, &headers, &params, false).await?;
    Ok(Json(job.wire).into_response())
}

fn cancellation_update(status: &str) -> Option<JobUpdate> {
    if matches!(status, "succeeded" | "failed" | "denied" | "cancelled") {
        return None;
    }
    Some(JobUpdate {
        status: "cancelled",
        error_code: Some("CANCELLED_BY_ACTOR"),
        error_message: Some("Cancelled before publication.".into()),
        completed_at: Some(now_micros()),
        ..JobUpdate::default()
    })
}

async fn cancel_transfer_job(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (mut scope, job) = job_prelude(&state, &auth, &headers, &params, true).await?;
    let Some(update) = cancellation_update(&job.status) else {
        return Ok(Json(job.wire).into_response());
    };
    let updated = scope.update_job(job.id, update).await?;
    scope.commit().await?;
    Ok(Json(updated.wire).into_response())
}

use ovg_storage::transfers::delegation::import_dispatchable;

/// Compare the user's reviewed attempt against the locked durable record.
/// Separate route ensures an older server cannot silently ignore the pin.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetryPin {
    operation_id: Uuid,
    source_asset_id: Uuid,
    request_fingerprint: String,
    attempt_count: i32,
    status: String,
    updated_at: String,
    scheduled_at: Option<String>,
}
fn matches_retry_pin(job: &ovg_storage::transfers::Job, pin: &RetryPin) -> bool {
    !pin.operation_id.is_nil()
        && !pin.source_asset_id.is_nil()
        && hex64(&pin.request_fingerprint)
        && job.kind == "import"
        && job.source_asset_id == Some(pin.source_asset_id)
        && job.wire["operation_id"] == json!(pin.operation_id)
        && job.request_fingerprint == pin.request_fingerprint
        && job.attempt_count == pin.attempt_count
        && job.status == pin.status
        && job.wire["updated_at"].as_str() == Some(pin.updated_at.as_str())
        && job.wire["scheduled_at"].as_str() == pin.scheduled_at.as_deref()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrepareDelegation {
    pin: RetryPin,
    grant_id: Uuid,
    principal_id: Uuid,
    credential_id: Uuid,
    expires_at: Timestamp,
    max_attempt: i32,
    acknowledge_staged_only: bool,
}
/// Rust-only routes (no FastAPI counterpart): machine principals are not granted them.
fn human_only(auth: &ReadActor) -> Result<(), Fail> {
    if auth.is_human() {
        Ok(())
    } else {
        Err(TransferError::detail(403, "Human project access required").into())
    }
}

async fn prepare_import_delegation(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let (mut scope, job) = job_prelude(&state, &auth, &headers, &params, true).await?;
    human_only(&auth)?;
    if raw.len() > 4096 {
        return Err(invalid());
    }
    let req: PrepareDelegation = body(&raw)?;
    if !req.acknowledge_staged_only {
        return Err(invalid());
    }
    if !matches_retry_pin(&job, &req.pin) {
        return Err(TransferError::conflict(
            "JOB_REVIEW_CHANGED",
            "Refresh and review the exact scheduled job.",
        )
        .into());
    }
    let result = scope
        .prepare_import_delegation(
            &job,
            req.principal_id,
            req.credential_id,
            req.expires_at,
            req.max_attempt,
            req.grant_id,
        )
        .await?;
    scope.commit().await?;
    Ok(Json(result).into_response())
}
async fn list_import_delegations(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (mut scope, job) = job_prelude(&state, &auth, &headers, &params, false).await?;
    human_only(&auth)?;
    let result = scope.list_import_delegations(job.id).await?;
    scope.commit().await?;
    Ok(Json(result).into_response())
}
async fn revoke_import_delegation(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (mut scope, job) = job_prelude(&state, &auth, &headers, &params, true).await?;
    human_only(&auth)?;
    let grant_id = param(&params, "grant_id").ok_or_else(invalid)?;
    let result = scope.revoke_import_delegation(job.id, grant_id).await?;
    scope.commit().await?;
    Ok(Json(result).into_response())
}
async fn retry_pinned_transfer_job(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
    raw: Bytes,
) -> Reply {
    let (scope, job) = job_prelude(&state, &auth, &headers, &params, true).await?;
    human_only(&auth)?;
    if raw.len() > 4096 {
        return Err(invalid());
    }
    let pin: RetryPin = body(&raw)?;
    if !matches_retry_pin(&job, &pin) {
        return Err(TransferError::conflict(
            "JOB_REVIEW_CHANGED",
            "Import job differs from the reviewed attempt. Refresh and confirm again.",
        )
        .into());
    }
    retry_locked(&state, &auth, scope, job).await
}
async fn retry_transfer_job(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (scope, job) = job_prelude(&state, &auth, &headers, &params, true).await?;
    retry_locked(&state, &auth, scope, job).await
}
async fn retry_locked(
    state: &AppState,
    auth: &ReadActor,
    mut scope: TransferScope<'_>,
    job: ovg_storage::transfers::Job,
) -> Reply {
    if !import_dispatchable(&job, now_micros()) {
        return Err(TransferError::conflict("JOB_NOT_RETRYABLE","Import must be due, recoverable, or active for at least 15 minutes; maximum five attempts.").into());
    }
    let ids = (scope.organization_id(), scope.project_id());
    // Validate before claiming a new attempt. All checks and transition hold
    // the same job/project lock, so concurrent retry cannot claim twice.
    let asset_id = job
        .source_asset_id
        .ok_or_else(|| TransferError::internal("import job without asset"))?;
    let (asset, payload) = load_asset(
        state,
        &mut scope,
        asset_id,
        "Source asset unavailable for retry.",
    )
    .await?;
    let opts = &job.options;
    let text = |key: &str| opts.get(key).and_then(Value::as_str);
    let inspection = inspect_payload(
        &asset,
        &payload,
        &inspect_options(
            &asset,
            text("selected_member"),
            opts.get("declared_source_crs").and_then(Value::as_i64),
            opts.get("target_crs").and_then(Value::as_i64),
            text("declared_encoding"),
        ),
    )
    .await?;
    let approved = opts["approved_conversions"]
        .as_array()
        .ok_or_else(invalid)?;
    if !inspection.confirmable
        || job.wire["inspection_report"]["inspection_fingerprint"] != inspection.fingerprint
        || inspection
            .conversions
            .iter()
            .any(|c| c.requires_approval && !approved.iter().any(|a| a.as_str() == Some(c.code)))
    {
        return Err(TransferError::conflict(
            "STALE_INSPECTION",
            "Import inspection or required approvals changed; inspect again.",
        )
        .into());
    }
    let source_name = text("source_name").unwrap_or_default().to_string();
    let layer_name = text("layer_name").unwrap_or_default().to_string();
    let next = job.attempt_count + 1;
    scope
        .update_job(
            job.id,
            JobUpdate {
                status: "active",
                attempt_count: Some(next),
                ..JobUpdate::default()
            },
        )
        .await?;
    scope.record_attempt(job.id, next, now_micros()).await?;
    scope.commit().await?;
    let job = execute_import(
        state,
        auth,
        ids,
        job.id,
        next,
        &asset,
        inspection,
        &source_name,
        &layer_name,
    )
    .await?;
    Ok(Json(job).into_response())
}

async fn artifact_prelude<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
) -> Result<(TransferScope<'a>, Uuid, ovg_storage::transfers::Artifact), Fail> {
    let mut scope = prelude(state, auth, headers, params, false).await?;
    let artifact_id = param(params, "artifact_id").ok_or_else(invalid)?;
    scope.authorize(false).await?;
    let artifact = scope
        .get_artifact(artifact_id)
        .await?
        .ok_or_else(|| TransferError::not_found("Derived artifact not found."))?;
    Ok((scope, artifact_id, artifact))
}

async fn get_derived_artifact(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (_scope, _, artifact) = artifact_prelude(&state, &auth, &headers, &params).await?;
    Ok(Json(artifact.wire).into_response())
}

async fn download_derived_artifact(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path(params): Params,
) -> Reply {
    let (mut scope, artifact_id, artifact) =
        artifact_prelude(&state, &auth, &headers, &params).await?;
    if artifact.state == "expired" || Timestamp::now() >= artifact.expires_at {
        if artifact.state != "expired" {
            scope.mark_artifact_state(artifact_id, "expired").await?;
            scope.commit().await?;
        }
        return Err(TransferError::coded(
            410,
            "ARTIFACT_EXPIRED",
            "Export artifact has expired; request a new authorized export.",
        )
        .into());
    }
    if artifact.state != "ready" {
        return Err(TransferError::coded(
            410,
            "ARTIFACT_UNAVAILABLE",
            "Export artifact is unavailable; request a new authorized export.",
        )
        .into());
    }
    let store = Store::new(&state);
    let (file, length) = match store
        .open_verified(&artifact.storage_key, &artifact.sha256)
        .await
    {
        Ok(opened) => opened,
        Err(error @ TransferError::Coded { status: 410, .. }) => {
            scope
                .mark_artifact_state(artifact_id, "unavailable")
                .await?;
            scope.commit().await?;
            return Err(error.into());
        }
        Err(error) => return Err(error.into()),
    };
    // Release the project locks before the (possibly slow) client download.
    scope.commit().await?;
    let header_value = |value: &str| {
        HeaderValue::from_str(value).map_err(|_| TransferError::internal("unsafe artifact header"))
    };
    let mut response = Response::new(Body::from_stream(store::file_stream(file)));
    let response_headers = response.headers_mut();
    response_headers.insert(header::CONTENT_TYPE, header_value(&artifact.content_type)?);
    response_headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    response_headers.insert(
        header::CONTENT_DISPOSITION,
        header_value(&format!("attachment; filename=\"{}\"", artifact.filename))?,
    );
    response_headers.insert("x-content-sha256", header_value(&artifact.sha256)?);
    response_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[cfg(test)]
mod transfer_unit_tests {
    use super::*;

    #[test]
    fn converted_upload_discloses_source_file() {
        let kml = b"<kml>abc</kml>";
        let format = ovg_formats::Format::sniff(kml, "a.kml").unwrap();
        let wire = source_file_wire(format, kml);
        assert_eq!(wire["format"], "kml");
        assert_eq!(wire["byte_size"], 14);
        assert_eq!(wire.as_object().unwrap().len(), 3);
        assert_eq!(
            source_file_wire(ovg_formats::Format::Csv, b"abc")["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            source_file_wire(ovg_formats::Format::GeoParquet, b"")["format"],
            "parquet"
        );
        // GeoJSON and Shapefile ZIP are stored as sent and get no source_file.
        assert!(
            ovg_formats::Format::sniff(b"{\"type\":\"FeatureCollection\"}", "a.geojson").is_none()
        );
        assert!(ovg_formats::Format::sniff(b"PK\x03\x04rest", "a.zip").is_none());
    }

    #[test]
    fn cloud_candidate_routes_are_off_by_default() {
        let mut config = crate::config::AppConfig::default();
        assert!(!config.cloud_uploads_candidate);
        let refused = cloud_candidate(&config).err().unwrap().into_response();
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        config.cloud_uploads_candidate = true;
        assert!(cloud_candidate(&config).is_ok());
    }

    #[test]
    fn cloud_quota_wire_fails_closed_and_never_underflows() {
        assert_eq!(cloud_quota_wire(None, true)["enabled"], false);
        // No quota means no uploads, whatever the write flag says.
        assert_eq!(cloud_quota_wire(None, true)["uploads_enabled"], false);
        assert_eq!(cloud_quota_wire(None, false)["available_bytes"], 0);
        let quota = cloud_quota_wire(Some((100, 30, 20)), false);
        assert_eq!(quota["available_bytes"], 50);
        // Provisioned quota is reported separately from write enablement.
        assert_eq!(quota["enabled"], true);
        assert_eq!(quota["uploads_enabled"], false);
        assert_eq!(
            cloud_quota_wire(Some((100, 0, 0)), true)["uploads_enabled"],
            true
        );
        // A limit lowered below usage reports zero, not a negative number.
        assert_eq!(
            cloud_quota_wire(Some((10, 30, 20)), false)["available_bytes"],
            0
        );
        assert_eq!(
            cloud_quota_wire(Some((i64::MAX, 0, 0)), false)["available_bytes"],
            i64::MAX
        );
    }

    #[test]
    fn cloud_upload_wire_hides_storage_internals() {
        use ovg_storage::transfers::cloud_uploads::{CloudUpload, DeclaredPart, UploadState};
        let now = ovg_storage::transfers::now_micros();
        let upload = CloudUpload {
            id: Uuid::nil(),
            filename: "ortho.tif".into(),
            object_key: "orgs/a/projects/b/artifacts/c/v1/ortho.tif".into(),
            parts: vec![DeclaredPart {
                number: 1,
                size: 3,
                checksum_sha256: "x".into(),
            }],
            total_bytes: 3,
            provider_upload_id: Some("provider-secret-id".into()),
            committed_etag: None,
            state: UploadState::Uploading,
            revision: 2,
            expires_at: now,
            created_at: now,
        };
        let wire = cloud_upload_wire(&upload).to_string();
        assert!(wire.contains("\"state\":\"uploading\""));
        assert!(wire.contains("\"part_count\":1"));
        for hidden in ["orgs/", "provider-secret-id", "checksum"] {
            assert!(!wire.contains(hidden), "{hidden}");
        }
    }

    #[test]
    fn cancellation_is_terminal_safe_and_marks_active_work() {
        for status in ["succeeded", "failed", "denied", "cancelled"] {
            assert!(cancellation_update(status).is_none());
        }
        for status in ["active", "queued", "recoverable_failed"] {
            let update = cancellation_update(status).expect("cancellable status");
            assert_eq!(update.status, "cancelled");
            assert_eq!(update.error_code, Some("CANCELLED_BY_ACTOR"));
            assert!(update.completed_at.is_some());
        }
    }

    #[test]
    fn pinned_retry_matches_exact_reviewed_attempt() {
        let asset = Uuid::new_v4();
        let operation = Uuid::new_v4();
        let j = ovg_storage::transfers::Job {
            id: Uuid::new_v4(),
            kind: "import".into(),
            status: "queued".into(),
            request_fingerprint: "a".repeat(64),
            attempt_count: 0,
            source_asset_id: Some(asset),
            options: json!({}),
            wire: json!({"operation_id":operation,"updated_at":"2026-11-29T00:00:00.123456Z","scheduled_at":"2026-11-29T01:00:00Z"}),
        };
        let exact = json!({"operation_id":operation,"source_asset_id":asset,"request_fingerprint":"a".repeat(64),"attempt_count":0,"status":"queued","updated_at":"2026-11-29T00:00:00.123456Z","scheduled_at":"2026-11-29T01:00:00Z"});
        assert!(matches_retry_pin(
            &j,
            &serde_json::from_value(exact.clone()).unwrap()
        ));
        for (key, value) in [
            ("operation_id", json!(Uuid::new_v4())),
            ("source_asset_id", json!(Uuid::new_v4())),
            ("request_fingerprint", json!("b".repeat(64))),
            ("attempt_count", json!(1)),
            ("status", json!("active")),
            ("updated_at", json!("2026-11-29T00:00:00.123457Z")),
            ("scheduled_at", Value::Null),
        ] {
            let mut altered = exact.clone();
            altered[key] = value;
            assert!(!matches_retry_pin(
                &j,
                &serde_json::from_value(altered).unwrap()
            ));
        }
        let mut extra = exact;
        extra["unexpected"] = json!(true);
        assert!(serde_json::from_value::<RetryPin>(extra).is_err());
    }
    #[test]
    fn scheduled_and_interrupted_import_dispatch_policy() {
        let now = "2026-01-01T10:00:00Z".parse::<Timestamp>().unwrap();
        let mut j = ovg_storage::transfers::Job {
            id: Uuid::new_v4(),
            kind: "import".into(),
            status: "queued".into(),
            request_fingerprint: "a".repeat(64),
            attempt_count: 0,
            source_asset_id: Some(Uuid::new_v4()),
            options: json!({"scheduled_at":now+Duration::minutes(1)}),
            wire: json!({"updated_at":now}),
        };
        assert!(!import_dispatchable(&j, now));
        assert!(import_dispatchable(&j, now + Duration::minutes(1)));
        j.status = "active".into();
        j.attempt_count = 1;
        assert!(!import_dispatchable(&j, now + Duration::minutes(14)));
        assert!(import_dispatchable(&j, now + Duration::minutes(15)));
        j.status = "recoverable_failed".into();
        assert!(import_dispatchable(&j, now));
        j.attempt_count = 5;
        assert!(!import_dispatchable(&j, now));
        j.attempt_count = 1;
        for status in ["cancelled", "succeeded", "failed", "denied"] {
            j.status = status.into();
            assert!(!import_dispatchable(&j, now));
        }
        j.status = "recoverable_failed".into();
        j.kind = "export".into();
        assert!(!import_dispatchable(&j, now));
        j.kind = "import".into();
        j.status = "queued".into();
        j.attempt_count = 0;
        j.options = json!({});
        assert!(!import_dispatchable(&j, now));
    }
    #[test]
    fn transfer_limits_are_bounded() {
        assert_eq!(PAGE_ROWS, 1000);
        assert_eq!(FLUSH_BYTES, 64 * 1024);
        assert_eq!(MAX_TRANSFER_FEATURES, 50_000);
        assert_eq!(MAX_UPLOAD_BYTES, 25 * 1024 * 1024);
    }
}
