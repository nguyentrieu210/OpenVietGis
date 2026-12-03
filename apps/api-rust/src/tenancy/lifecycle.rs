//! SPEC 085 §04A project publish (staged), clone and lineage routes. UNVERIFIED.
//!
//! Publish: `POST project-publications` stages a hidden project and its manifest,
//! the publisher fills it through the normal catalog and changeset routes, and
//! `commit` verifies the inventory and publishes atomically; `abort` and `GET`
//! let a crashed or disconnected client recover the exact state. Coded conflicts
//! and validation errors use the standard JSON error envelope.

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use ovg_core::AppError;
#[cfg(test)]
use ovg_storage::tenancy::CloneRelation;
use ovg_storage::tenancy::{CloneInput, LayerBinding, PublishInput};
use serde::Deserialize;
use serde_json::Value;

use super::{begin, clean_name, clean_slug, uuid, Result, TenancyError};
use crate::identity::{require_csrf, HumanSession, IdentityError};
use crate::AppState;

const PUBLICATION_STATUSES: [&str; 3] = ["staged", "committed", "aborted"];

pub(super) fn router() -> Router<AppState> {
    const ORG: &str = "/organizations/{organization_id}";
    Router::new()
        .route(
            &format!("{ORG}/project-publications"),
            get(list_publications).post(stage_publication),
        )
        .route(
            &format!("{ORG}/project-publications/{{publication_id}}"),
            get(get_publication),
        )
        .route(
            &format!("{ORG}/project-publications/{{publication_id}}/commit"),
            post(commit_publication),
        )
        .route(
            &format!("{ORG}/project-publications/{{publication_id}}/abort"),
            post(abort_publication),
        )
        .route(
            &format!("{ORG}/projects/{{project_id}}/clone"),
            post(clone_project),
        )
        .route(
            &format!("{ORG}/projects/{{project_id}}/lineage"),
            get(project_lineage),
        )
}

/// Conflicts, validation, rate limits and retryable busy/timeout errors carry a stable code; the rest keep the
/// tenancy `detail` shape.
fn coded(error: AppError) -> TenancyError {
    match error {
        AppError::Conflict { .. }
        | AppError::Validation { .. }
        | AppError::RateLimited { .. }
        | AppError::ServiceUnavailable { .. } => TenancyError::Identity(IdentityError::from(error)),
        other => other.into(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| TenancyError::InvalidRequest)
}

/// Name and slug rules of project creation, including the column limits.
fn clean_identity(name: &str, slug: &str) -> Result<(String, String)> {
    let (name, slug) = (clean_name(name)?, clean_slug(slug)?);
    if name.chars().count() > 200 || slug.chars().count() > 120 {
        return Err(TenancyError::InvalidRequest);
    }
    Ok((name, slug))
}

async fn stage_publication(
    State(state): State<AppState>,
    session: HumanSession,
    headers: HeaderMap,
    Path(organization_id): Path<String>,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>)> {
    require_csrf(&state, &session, &headers)?;
    let organization_id = uuid(&organization_id)?;
    let mut input: PublishInput = parse(&body)?;
    (input.name, input.slug) = clean_identity(&input.name, &input.slug)?;
    let mut tx = begin(&state, &session).await?;
    let (publication, created) = tx
        .stage_publication(organization_id, &input)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(publication)))
}

#[derive(Deserialize)]
struct PublicationQuery {
    status: Option<String>,
}

async fn list_publications(
    State(state): State<AppState>,
    session: HumanSession,
    Path(organization_id): Path<String>,
    Query(query): Query<PublicationQuery>,
) -> Result<Json<Vec<Value>>> {
    let organization_id = uuid(&organization_id)?;
    if query
        .status
        .as_deref()
        .is_some_and(|status| !PUBLICATION_STATUSES.contains(&status))
    {
        return Err(TenancyError::InvalidRequest);
    }
    let mut tx = begin(&state, &session).await?;
    let items = tx
        .list_publications(organization_id, query.status.as_deref())
        .await
        .map_err(coded)?;
    tx.commit().await?;
    Ok(Json(items))
}

async fn get_publication(
    State(state): State<AppState>,
    session: HumanSession,
    Path((organization_id, publication_id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let organization_id = uuid(&organization_id)?;
    let publication_id = uuid(&publication_id)?;
    let mut tx = begin(&state, &session).await?;
    let publication = tx
        .get_publication(organization_id, publication_id)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    Ok(Json(publication))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitBody {
    layers: Vec<LayerBinding>,
}

async fn commit_publication(
    State(state): State<AppState>,
    session: HumanSession,
    headers: HeaderMap,
    Path((organization_id, publication_id)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<Value>> {
    require_csrf(&state, &session, &headers)?;
    let organization_id = uuid(&organization_id)?;
    let publication_id = uuid(&publication_id)?;
    let body: CommitBody = parse(&body)?;
    if !(1..=200).contains(&body.layers.len()) {
        return Err(TenancyError::InvalidRequest);
    }
    let mut tx = begin(&state, &session).await?;
    let (publication, _) = tx
        .commit_publication(organization_id, publication_id, body.layers)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    Ok(Json(publication))
}

async fn abort_publication(
    State(state): State<AppState>,
    session: HumanSession,
    headers: HeaderMap,
    Path((organization_id, publication_id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    require_csrf(&state, &session, &headers)?;
    let organization_id = uuid(&organization_id)?;
    let publication_id = uuid(&publication_id)?;
    let mut tx = begin(&state, &session).await?;
    let (publication, _) = tx
        .abort_publication(organization_id, publication_id)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    Ok(Json(publication))
}

async fn clone_project(
    State(state): State<AppState>,
    session: HumanSession,
    headers: HeaderMap,
    Path((organization_id, project_id)): Path<(String, String)>,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>)> {
    require_csrf(&state, &session, &headers)?;
    let organization_id = uuid(&organization_id)?;
    let project_id = uuid(&project_id)?;
    let mut input: CloneInput = parse(&body)?;
    (input.name, input.slug) = clean_identity(&input.name, &input.slug)?;
    let mut tx = begin(&state, &session).await?;
    let (result, created) = tx
        .clone_project(organization_id, project_id, &input)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(result)))
}

async fn project_lineage(
    State(state): State<AppState>,
    session: HumanSession,
    Path((organization_id, project_id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let organization_id = uuid(&organization_id)?;
    let project_id = uuid(&project_id)?;
    let mut tx = begin(&state, &session).await?;
    let lineage = tx
        .project_lineage(organization_id, project_id)
        .await
        .map_err(coded)?;
    tx.commit().await?;
    Ok(Json(lineage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coded_errors_keep_their_code_and_others_keep_the_detail_shape() {
        assert!(matches!(
            coded(AppError::conflict("PROJECT_SLUG_EXISTS", "x")),
            TenancyError::Identity(_)
        ));
        assert!(matches!(
            coded(AppError::validation("INVALID_MANIFEST", "x")),
            TenancyError::Identity(_)
        ));
        for retryable in [
            AppError::service_unavailable("LIFECYCLE_BUSY", "retry"),
            AppError::rate_limited(Some(60)),
        ] {
            assert!(matches!(coded(retryable), TenancyError::Identity(_)));
        }
        assert!(matches!(
            coded(AppError::not_found("publication not found")),
            TenancyError::Detail(StatusCode::NOT_FOUND, _)
        ));
        assert!(matches!(
            coded(AppError::forbidden("missing permission: project.manage")),
            TenancyError::Detail(StatusCode::FORBIDDEN, _)
        ));
    }

    #[test]
    fn bodies_are_strict() {
        assert!(parse::<CommitBody>(br#"{"layers":[],"extra":1}"#).is_err());
        assert!(
            parse::<CommitBody>(br#"{"layers":[{"local_layer_id":"a","layer_id":"x"}]}"#).is_err()
        );
        let ok = parse::<CommitBody>(
            br#"{"layers":[{"local_layer_id":"a","layer_id":"00000000-0000-0000-0000-000000000001"}]}"#,
        );
        assert_eq!(ok.ok().map(|body| body.layers.len()), Some(1));
        assert!(parse::<CloneInput>(br#"{"operation_id":"nope","name":"a","slug":"a"}"#).is_err());
        let id = "00000000-0000-0000-0000-000000000001";
        let fork = format!(r#"{{"operation_id":"{id}","name":"a","slug":"a","relation":"fork"}}"#);
        assert_eq!(
            parse::<CloneInput>(fork.as_bytes())
                .ok()
                .map(|i| i.relation),
            Some(CloneRelation::Fork)
        );
        let bad =
            format!(r#"{{"operation_id":"{id}","name":"a","slug":"a","relation":"publish"}}"#);
        assert!(parse::<CloneInput>(bad.as_bytes()).is_err());
    }

    #[test]
    fn identity_is_cleaned_and_bounded() {
        assert_eq!(
            clean_identity(" Ha Noi ", " Ha-Noi ").ok(),
            Some(("Ha Noi".to_owned(), "ha-noi".to_owned()))
        );
        assert!(clean_identity(&"x".repeat(201), "a").is_err());
        assert!(clean_identity("a", &"x".repeat(121)).is_err());
        assert!(clean_identity("a", "bad slug").is_err());
    }
}
