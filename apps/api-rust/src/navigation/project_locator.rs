use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use ovg_core::AppError;
use ovg_storage::{catalog::ProjectReadPolicy, project_locator as store};
use serde::Deserialize;
use std::sync::LazyLock;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::catalog::{project_read, CatalogError};
use crate::{identity::HumanSession, AppState};

static SEARCHES: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));

pub(super) fn router() -> Router<AppState> {
    Router::new().route(
        "/organizations/{organization_id}/projects/{project_id}/navigation/locator",
        get(search),
    )
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    All,
    Layer,
    Feature,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    q: String,
    #[serde(default)]
    kind: Kind,
}

fn terms(text: &str) -> Result<Vec<String>, CatalogError> {
    let text = text.trim();
    if text.len() > 512
        || !(2..=120).contains(&text.chars().count())
        || text.chars().any(char::is_control)
    {
        return Err(CatalogError::InvalidRequest);
    }
    let words: Vec<_> = text.split_whitespace().map(str::to_owned).collect();
    if words.len() > 8 || !text.chars().any(char::is_alphanumeric) {
        return Err(CatalogError::InvalidRequest);
    }
    Ok(words)
}

async fn search(
    auth: HumanSession,
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    Query(input): Query<Input>,
) -> Result<impl IntoResponse, CatalogError> {
    let terms = terms(&input.q)?;
    let _permit = SEARCHES
        .try_acquire()
        .map_err(|_| AppError::rate_limited(Some(1)))?;
    let mut read = project_read(&state, &auth, org, project, ProjectReadPolicy::LayerAcl).await?;
    let results = store::search(
        &mut read,
        auth.actor_id(),
        &terms,
        !matches!(input.kind, Kind::Feature),
        !matches!(input.kind, Kind::Layer),
    )
    .await?;
    read.commit().await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(results)))
}

#[cfg(test)]
mod tests {
    use super::terms;

    #[test]
    fn words_are_bounded_and_kept_literal() {
        assert_eq!(terms("  Đường  12%  ").ok().unwrap(), ["Đường", "12%"]);
        for bad in ["", "a", "%_", "a\nb", "a b c d e f g h i"] {
            assert!(terms(bad).is_err());
        }
        assert!(terms(&"x".repeat(121)).is_err());
    }
}
