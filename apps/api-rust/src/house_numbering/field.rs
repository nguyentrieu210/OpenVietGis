//! Field survey, assignment, progress and survey sign-off routes.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use ovg_module_house_numbering::domain::{summarize_progress, SurveyResult};
use ovg_storage::house_numbering as store;
use ovg_storage::integration_hub::{self, EffectiveProjectLevel};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::{
    audit_actor, csrf, decode, module_edit, module_manage, module_read, path_id, scope_ids,
    HnResult, HouseNumberingError, BASE,
};
use crate::identity::HumanSession;
use crate::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(
            &format!("{BASE}/assignments"),
            get(list_assignments).post(create_assignment),
        )
        .route(
            &format!("{BASE}/assignments/{{assignment_id}}"),
            patch(reassign_assignment),
        )
        .route(&format!("{BASE}/surveys"), get(list_surveys))
        .route(
            &format!("{BASE}/surveys/{{survey_id}}/review"),
            post(review_survey),
        )
        .route(&format!("{BASE}/survey/sync"), post(sync_surveys))
        .route(
            &format!("{BASE}/survey/photos"),
            post(upload_photo).layer(DefaultBodyLimit::max(PHOTO_BODY_LIMIT)),
        )
        .route(&format!("{BASE}/progress"), get(progress))
        .route(&format!("{BASE}/progress/report.xlsx"), get(progress_xlsx))
        .route(
            &format!("{BASE}/survey-signoffs"),
            get(list_signoffs).post(sign_scope),
        )
        .route(
            &format!("{BASE}/survey-signoffs/{{signoff_id}}/revoke"),
            post(revoke_signoff),
        )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignmentBody {
    scope_kind: String,
    scope_id: Uuid,
    assignee_actor_id: Uuid,
    starts_on: ovg_core::timestamp::CalendarDate,
    #[serde(default)]
    ends_on: Option<ovg_core::timestamp::CalendarDate>,
    #[serde(default)]
    target_count: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReassignBody {
    expected_revision: i64,
    assignee_actor_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewBody {
    expected_revision: i64,
    decision: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncBody {
    operations: Vec<Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignBody {
    source_ids: Vec<Uuid>,
    ap: String,
    #[serde(default)]
    ten_duong: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeBody {
    reason: String,
}

/// Pydantic `str_strip_whitespace` then a length check.
fn stripped(value: &str, min: usize, max: usize) -> HnResult<&str> {
    let value = value.trim();
    let count = value.chars().count();
    if count < min || count > max {
        return Err(HouseNumberingError::InvalidRequest);
    }
    Ok(value)
}

async fn create_assignment(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<(StatusCode, Json<Value>)> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let body: AssignmentBody = decode(&body)?;
    let scope_kind = match body.scope_kind.as_str() {
        "area" => "area",
        "route" => "route",
        _ => return Err(HouseNumberingError::InvalidRequest),
    };
    let target_count = match body.target_count {
        None => None,
        Some(value) if value >= 0 => Some(i32::try_from(value).unwrap_or(i32::MAX)),
        Some(_) => return Err(HouseNumberingError::InvalidRequest),
    };
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let result = store::create_assignment(
        &mut edit,
        audit_actor(&auth),
        store::AssignmentInput {
            scope_kind,
            scope_id: body.scope_id,
            assignee_actor_id: body.assignee_actor_id,
            starts_on: body.starts_on,
            ends_on: body.ends_on,
            target_count,
        },
    )
    .await?;
    edit.commit().await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn reassign_assignment(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<Json<Value>> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let assignment_id = path_id(&params, "assignment_id")?;
    let body: ReassignBody = decode(&body)?;
    if body.expected_revision <= 0 {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let result = store::reassign_assignment(
        &mut edit,
        audit_actor(&auth),
        assignment_id,
        body.expected_revision,
        body.assignee_actor_id,
    )
    .await?;
    edit.commit().await?;
    Ok(Json(result))
}

async fn list_assignments(
    State(state): State<AppState>,
    auth: HumanSession,
    Path(params): Path<HashMap<String, String>>,
) -> HnResult<Json<Value>> {
    let (org, project) = scope_ids(&params)?;
    let mut read = module_read(&state, &auth, org, project).await?;
    let result = store::list_assignments(&mut read).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn list_surveys(
    State(state): State<AppState>,
    auth: HumanSession,
    Path(params): Path<HashMap<String, String>>,
    Query(query): Query<HashMap<String, String>>,
) -> HnResult<Json<Value>> {
    let (org, project) = scope_ids(&params)?;
    let mut read = module_read(&state, &auth, org, project).await?;
    let result = store::list_surveys(&mut read, query.get("state").map(String::as_str)).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn review_survey(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<Json<Value>> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let survey_id = path_id(&params, "survey_id")?;
    let body: ReviewBody = decode(&body)?;
    if body.expected_revision <= 0 || !matches!(body.decision.as_str(), "accepted" | "rejected") {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let result = store::review_survey(
        &mut edit,
        audit_actor(&auth),
        survey_id,
        body.expected_revision,
        &body.decision,
    )
    .await?;
    edit.commit().await?;
    Ok(Json(result))
}

async fn sync_surveys(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<Json<Value>> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let body: SyncBody = decode(&body)?;
    if !(1..=500).contains(&body.operations.len()) {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let mut edit = module_edit(&state, &auth, org, project).await?;
    let can_manage = integration_hub::catalog_context(&mut edit, auth.actor_id())
        .await?
        .level
        == EffectiveProjectLevel::Manage;
    let operations: Vec<Value> = body.operations.into_iter().map(Value::Object).collect();
    let result = store::sync_surveys(
        &mut edit,
        audit_actor(&auth),
        can_manage,
        &state.config.artifact_store_dir,
        &operations,
    )
    .await?;
    edit.commit().await?;
    Ok(Json(result))
}

/// Module-owned progress rule handed to storage, which cannot depend on a vertical module.
fn progress_summary(
    surveys: &[(String, String, String)],
    target: Option<i64>,
) -> Result<Value, String> {
    let surveys: Vec<SurveyResult> = surveys
        .iter()
        .map(|(building_id, condition, state)| SurveyResult {
            building_id: building_id.clone(),
            condition: condition.clone(),
            state: state.clone(),
        })
        .collect();
    let summary = summarize_progress(&surveys, target).map_err(|error| error.0)?;
    Ok(json!({
        "positions": summary.positions,
        "houses": summary.houses,
        "vacant": summary.vacant,
        "other": summary.other,
        "completion": summary.completion,
    }))
}

async fn progress(
    State(state): State<AppState>,
    auth: HumanSession,
    Path(params): Path<HashMap<String, String>>,
) -> HnResult<Json<Value>> {
    let (org, project) = scope_ids(&params)?;
    let mut read = module_read(&state, &auth, org, project).await?;
    let result = store::progress(&mut read, progress_summary).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn progress_xlsx(
    State(state): State<AppState>,
    auth: HumanSession,
    Path(params): Path<HashMap<String, String>>,
) -> HnResult<Response> {
    static REPORT_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let (org, project) = scope_ids(&params)?;
    let mut read = module_read(&state, &auth, org, project).await?;
    let permit = REPORT_SLOTS.try_acquire().map_err(|_| {
        HouseNumberingError::Detail(
            StatusCode::SERVICE_UNAVAILABLE,
            "Progress report workers are busy.".to_owned(),
        )
    })?;
    let summary = store::progress(&mut read, progress_summary).await?;
    let rows = store::progress_report_rows(&mut read).await?;
    read.commit().await?;
    let bytes = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        super::progress_report::build(&summary, &rows)
    })
    .await
    .map_err(|_| ovg_core::AppError::internal("progress report worker failed"))??;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"house-numbering-progress.xlsx\"",
            ),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

async fn list_signoffs(
    State(state): State<AppState>,
    auth: HumanSession,
    Path(params): Path<HashMap<String, String>>,
    Query(query): Query<HashMap<String, String>>,
) -> HnResult<Json<Value>> {
    let (org, project) = scope_ids(&params)?;
    let source_id = path_id(&query, "source_id")?;
    let mut read = module_read(&state, &auth, org, project).await?;
    let result = store::list_signoffs(&mut read, source_id).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn sign_scope(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<(StatusCode, Json<Value>)> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let body: SignBody = decode(&body)?;
    if !(1..=20).contains(&body.source_ids.len()) {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let ap = stripped(&body.ap, 1, 200)?;
    let ten_duong = match body.ten_duong.as_deref() {
        Some(value) => Some(stripped(value, 1, 300)?),
        None => None,
    };
    let note = match body.note.as_deref() {
        Some(value) => Some(stripped(value, 0, 1000)?),
        None => None,
    };
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let result = store::sign_scope(
        &mut edit,
        audit_actor(&auth),
        &body.source_ids,
        ap,
        ten_duong,
        note,
    )
    .await?;
    edit.commit().await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn revoke_signoff(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<Json<Value>> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let signoff_id = path_id(&params, "signoff_id")?;
    let body: RevokeBody = decode(&body)?;
    let reason = stripped(&body.reason, 3, 1000)?;
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let result = store::revoke_signoff(&mut edit, audit_actor(&auth), signoff_id, reason).await?;
    edit.commit().await?;
    Ok(Json(result))
}

/// Room for the 15 MiB photo limit plus multipart framing.
const PHOTO_BODY_LIMIT: usize = 16 * 1024 * 1024;

/// Minimal `multipart/form-data` reader: `(content_type, bytes)` of the `file` part.
fn multipart_file(headers: &HeaderMap, body: &[u8]) -> Option<(String, Vec<u8>)> {
    let content_type = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    let boundary = content_type.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| value.trim().trim_matches('"').to_owned())
    })?;
    let delimiter = format!("--{boundary}").into_bytes();
    let find = |haystack: &[u8], needle: &[u8], from: usize| {
        haystack
            .get(from..)?
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|index| index + from)
    };
    let mut cursor = find(body, &delimiter, 0)? + delimiter.len();
    loop {
        if body.get(cursor..cursor + 2) == Some(&b"--"[..]) {
            return None;
        }
        let head_start = find(body, b"\r\n", cursor)? + 2;
        let head_end = find(body, b"\r\n\r\n", head_start)?;
        let head = std::str::from_utf8(&body[head_start..head_end]).ok()?;
        let data_start = head_end + 4;
        let mut closing = b"\r\n".to_vec();
        closing.extend_from_slice(&delimiter);
        let data_end = find(body, &closing, data_start)?;
        let mut name = None;
        let mut part_type = None;
        for line in head.split("\r\n") {
            let (key, value) = line.split_once(':')?;
            if key.trim().eq_ignore_ascii_case("content-disposition") {
                name = value.split(';').find_map(|item| {
                    let (k, v) = item.trim().split_once('=')?;
                    (k.trim() == "name").then(|| v.trim().trim_matches('"').to_owned())
                });
            } else if key.trim().eq_ignore_ascii_case("content-type") {
                part_type = Some(value.trim().to_owned());
            }
        }
        if name.as_deref() == Some("file") {
            return Some((
                part_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
                body[data_start..data_end].to_vec(),
            ));
        }
        cursor = data_end + closing.len();
    }
}

async fn upload_photo(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<(StatusCode, Json<Value>)> {
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let (content_type, data) =
        multipart_file(&headers, &body).ok_or(HouseNumberingError::InvalidRequest)?;
    let mut edit = module_edit(&state, &auth, org, project).await?;
    let result = store::upload_photo(
        &mut edit,
        audit_actor(&auth),
        &state.config.artifact_store_dir,
        &content_type,
        &data,
    )
    .await?;
    edit.commit().await?;
    Ok((StatusCode::CREATED, Json(result)))
}
