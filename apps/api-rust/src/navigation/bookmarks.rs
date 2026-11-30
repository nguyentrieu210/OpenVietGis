use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use ovg_storage::editing::{EditError, EditScope};
use ovg_storage::navigation_bookmarks::{self as store, Bookmark};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::edit_auth::{full_project_read, require_csrf, Actor, Failure};
use crate::identity::HumanSession;
use crate::AppState;

const CRS: &str = "EPSG:4326";

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/organizations/{organization_id}/projects/{project_id}/me/navigation-bookmarks",
            get(read).put(write),
        )
        .layer(DefaultBodyLimit::max(320000))
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BookmarkScope {
    account_id: Uuid,
    organization_id: Uuid,
    project_id: Uuid,
}

impl BookmarkScope {
    fn verified(scope: &EditScope<'_>) -> Self {
        Self {
            account_id: scope.actor_id(),
            organization_id: scope.organization_id(),
            project_id: scope.project_id(),
        }
    }
}

fn snapshot(scope: BookmarkScope, revision: i32, items: Vec<Bookmark>) -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "scope": scope, "crs": CRS, "revision": revision, "items": items })),
    )
}

fn unavailable() -> EditError {
    EditError::detail(503, "Navigation bookmark storage unavailable")
}

async fn read(
    State(state): State<AppState>,
    Path((organization, project)): Path<(String, String)>,
    session: HumanSession,
) -> Result<impl IntoResponse, Failure> {
    let actor = Actor::Human(session);
    let mut scope = full_project_read(&state, &actor, &organization, &project).await?;
    let verified = BookmarkScope::verified(&scope);
    let (revision, items) = store::read(&mut scope).await.map_err(|_| unavailable())?;
    scope.commit().await?;
    Ok(snapshot(verified, revision, items))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    scope: BookmarkScope,
    crs: String,
    revision: i32,
    items: Vec<Bookmark>,
}

impl Write {
    fn valid(&self) -> bool {
        self.crs == CRS && (0..i32::MAX).contains(&self.revision) && store::valid(&self.items)
    }
}

async fn write(
    State(state): State<AppState>,
    Path((organization, project)): Path<(String, String)>,
    session: HumanSession,
    headers: HeaderMap,
    Json(input): Json<Write>,
) -> Result<impl IntoResponse, Failure> {
    let actor = Actor::Human(session);
    require_csrf(&state, &actor, &headers)?;
    if !input.valid() {
        return Err(EditError::detail(422, "Invalid navigation bookmarks").into());
    }
    let mut scope = full_project_read(&state, &actor, &organization, &project).await?;
    let verified = BookmarkScope::verified(&scope);
    // The client echoes the scope it read. Storage still derives scope from the session.
    if input.scope != verified {
        return Err(EditError::detail(409, "Navigation bookmark scope changed").into());
    }
    let revision = store::write(&mut scope, input.revision, &input.items)
        .await
        .map_err(|_| unavailable())?
        .ok_or_else(|| EditError::detail(409, "Navigation bookmarks changed elsewhere"))?;
    scope.commit().await?;
    Ok(snapshot(verified, revision, input.items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn input() -> Value {
        json!({"crs":"EPSG:4326","revision":0,"scope":{
            "account_id":"93cf7cef-f426-421c-a4d7-e7ea8f6bba53",
            "organization_id":"fd28fea8-869b-4bd5-b7fa-4be61c8d5c43",
            "project_id":"d301b5ec-fc10-42a9-9c78-7739b6e80908"
        },"items":[{
            "id":"acf8907b-3ffe-4db0-982f-329bd12c5519","label":"Địa điểm ở Biên Hòa",
            "point":[106.8,10.9],"extent":[106.7,10.8,106.9,11.0],"source":"OpenStreetMap",
            "attribution":"© OpenStreetMap contributors","osm_id":42,"osm_type":"node"
        }]})
    }

    fn valid(value: Value) -> bool {
        serde_json::from_value::<Write>(value).is_ok_and(|input| input.valid())
    }

    #[test]
    fn validates_crs_coordinates_and_metadata() {
        assert!(valid(input()));
        let mut value = input();
        value["crs"] = json!("EPSG:3857");
        assert!(!valid(value));
        let mut value = input();
        value["items"][0]["point"] = json!([10.9, 106.8]);
        assert!(!valid(value));
        let mut value = input();
        value["items"][0]["extent"] = json!([106.7, 11.0, 106.9, 10.8]);
        assert!(!valid(value));
        let mut value = input();
        value["items"][0]["label"] = json!("invalid\nlabel");
        assert!(!valid(value));
        let mut value = input();
        value["items"][0]["osm_id"] = json!(9_007_199_254_740_992u64);
        assert!(!valid(value));
    }

    #[test]
    fn rejects_unknown_scope_fields_duplicates_and_limit_overflow() {
        let mut value = input();
        value["user_id"] = json!("another-account");
        assert!(!valid(value));
        let mut value = input();
        value["items"][0]["project_id"] = json!("another-project");
        assert!(!valid(value));
        let mut value = input();
        value["items"] = json!([value["items"][0], value["items"][0]]);
        assert!(!valid(value));
        let mut value = input();
        value["items"] = json!(vec![value["items"][0].clone(); store::MAX_BOOKMARKS + 1]);
        assert!(!valid(value));
    }
}
