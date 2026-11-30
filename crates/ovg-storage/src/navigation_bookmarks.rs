//! Compare-and-swap on a human's private bookmark list within an authorized project.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use crate::editing::EditScope;

pub const MAX_BOOKMARKS: usize = 100;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    id: Uuid,
    label: String,
    point: [f64; 2],
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    extent: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attribution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    osm_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    osm_type: Option<String>,
}

fn point([lon, lat]: [f64; 2]) -> bool {
    lon.abs() <= 180.0 && lat.abs() <= 85.051_128_78
}

fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().take(max + 1).count() <= max
        && !value.chars().any(char::is_control)
}

pub fn valid(items: &[Bookmark]) -> bool {
    if items.len() > MAX_BOOKMARKS {
        return false;
    }
    let mut ids = HashSet::with_capacity(items.len());
    items.iter().all(|item| {
        !item.id.is_nil()
            && ids.insert(item.id)
            && text(&item.label, 300)
            && point(item.point)
            && text(&item.source, 100)
            && item
                .attribution
                .as_deref()
                .map_or(true, |value| text(value, 200))
            && item.extent.map_or(true, |[west, south, east, north]| {
                point([west, south]) && point([east, north]) && west != east && south < north
            })
            && item
                .osm_id
                .map_or(true, |id| (1..=9_007_199_254_740_991).contains(&id))
            && item
                .osm_type
                .as_deref()
                .map_or(true, |value| text(value, 12))
    })
}

pub async fn read(scope: &mut EditScope<'_>) -> Result<(i32, Vec<Bookmark>), sqlx::Error> {
    let row = sqlx::query_as::<_, (i32, Json<Vec<Bookmark>>)>(
        "SELECT revision, items FROM workspace.personal_navigation_bookmarks
         WHERE organization_id = $1 AND project_id = $2 AND user_id = $3",
    )
    .bind(scope.organization_id())
    .bind(scope.project_id())
    .bind(scope.actor_id())
    .fetch_optional(&mut **scope.tx_mut())
    .await?;
    Ok(row
        .map(|(revision, Json(items))| (revision, items))
        .unwrap_or_default())
}

pub async fn write(
    scope: &mut EditScope<'_>,
    expected: i32,
    items: &[Bookmark],
) -> Result<Option<i32>, sqlx::Error> {
    let statement = if expected == 0 {
        "INSERT INTO workspace.personal_navigation_bookmarks
         (organization_id, project_id, user_id, revision, items) VALUES ($1, $2, $3, 1, $4)
         ON CONFLICT (organization_id, project_id, user_id) DO NOTHING RETURNING revision"
    } else {
        "UPDATE workspace.personal_navigation_bookmarks SET revision = revision + 1, items = $4
         WHERE organization_id = $1 AND project_id = $2 AND user_id = $3 AND revision = $5
         RETURNING revision"
    };
    let mut query = sqlx::query_scalar(statement)
        .bind(scope.organization_id())
        .bind(scope.project_id())
        .bind(scope.actor_id())
        .bind(Json(items));
    if expected != 0 {
        query = query.bind(expected);
    }
    query.fetch_optional(&mut **scope.tx_mut()).await
}
