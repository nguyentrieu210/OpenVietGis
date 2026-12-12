//! QA-only manager commands for survey evidence and explicit assignment completion.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use ovg_core::AppError;
use ovg_storage::house_numbering as store;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    audit_actor, csrf, decode, module_manage, path_id, scope_ids, HnResult, HouseNumberingError,
    BASE,
};
use crate::identity::HumanSession;
use crate::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(
            &format!("{BASE}/assignments/{{assignment_id}}/survey-links"),
            post(link),
        )
        .route(
            &format!("{BASE}/assignments/{{assignment_id}}/complete"),
            post(complete),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkBody {
    expected_revision: i64,
    survey_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompleteBody {
    expected_revision: i64,
    request_id: Uuid,
    confirmed: bool,
}

fn require_candidate(state: &AppState) -> HnResult<()> {
    if !state.config.house_numbering_completion_candidate {
        return Err(AppError::not_found("assignment completion is unavailable").into());
    }
    Ok(())
}

async fn link(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<(StatusCode, Json<Value>)> {
    require_candidate(&state)?;
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let assignment = path_id(&params, "assignment_id")?;
    let body: LinkBody = decode(&body)?;
    if body.expected_revision <= 0 || body.survey_id.is_nil() {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let created = store::link_assignment_survey(
        &mut edit,
        audit_actor(&auth),
        assignment,
        body.expected_revision,
        body.survey_id,
    )
    .await?;
    edit.commit().await?;
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(json!({
            "assignment_id":assignment, "assignment_revision":body.expected_revision,
            "survey_id":body.survey_id
        })),
    ))
}

async fn complete(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> HnResult<(StatusCode, Json<Value>)> {
    require_candidate(&state)?;
    csrf(&state, &auth, &headers)?;
    let (org, project) = scope_ids(&params)?;
    let assignment = path_id(&params, "assignment_id")?;
    let body: CompleteBody = decode(&body)?;
    if body.expected_revision <= 0 || body.request_id.is_nil() || !body.confirmed {
        return Err(HouseNumberingError::InvalidRequest);
    }
    let mut edit = module_manage(&state, &auth, org, project).await?;
    let (result, created) = store::complete_assignment(
        &mut edit,
        audit_actor(&auth),
        assignment,
        body.expected_revision,
        body.request_id,
    )
    .await?;
    edit.commit().await?;
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result),
    ))
}
