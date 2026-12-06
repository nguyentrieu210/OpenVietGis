//! SPEC 090 OGC publishing switch, read and written inside the caller's authorized
//! `ProjectRead` (RLS-bound to one organization and project).

use ovg_core::AppError;
use ovg_core::Timestamp;
use serde_json::json;
use uuid::Uuid;

use crate::catalog::{db_error, ProjectRead};

/// Most layers one project publishes; capabilities documents stay bounded.
pub const MAX_PUBLISHED_LAYERS: i64 = 200;

/// Published layer IDs of the bound project, in a stable order.
pub async fn published_layer_ids(read: &mut ProjectRead<'_>) -> Result<Vec<Uuid>, AppError> {
    sqlx::query_scalar(
        "SELECT p.layer_id FROM spatial.ogc_publications p
         JOIN spatial.layers l ON l.organization_id = p.organization_id
              AND l.project_id = p.project_id AND l.id = p.layer_id
         WHERE p.organization_id = $1 AND p.project_id = $2 AND l.lifecycle = 'active'
         ORDER BY p.layer_id LIMIT $3",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(MAX_PUBLISHED_LAYERS)
    .fetch_all(&mut **read.transaction())
    .await
    .map_err(db_error)
}

/// Turn publishing on or off for one active layer and audit the change. The caller must hold
/// a `project.manage` scope (`ProjectReadPolicy::UnrestrictedManage`).
pub async fn set_published(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
    published: bool,
    actor_display: &str,
) -> Result<(), AppError> {
    if !read.is_project_manager() {
        return Err(AppError::forbidden("missing permission: project.manage"));
    }
    let (organization_id, project_id) = (read.organization_id(), read.project_id());
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM spatial.layers
         WHERE organization_id = $1 AND project_id = $2 AND id = $3 AND lifecycle = 'active')",
    )
    .bind(organization_id)
    .bind(project_id)
    .bind(layer_id)
    .fetch_one(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    if !active {
        return Err(AppError::not_found("layer not found"));
    }
    if published {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM spatial.ogc_publications
             WHERE organization_id = $1 AND project_id = $2 AND layer_id <> $3",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(layer_id)
        .fetch_one(&mut **read.transaction())
        .await
        .map_err(db_error)?;
        if count >= MAX_PUBLISHED_LAYERS {
            return Err(AppError::validation(
                "OGC_PUBLICATION_LIMIT",
                "too many published layers in this project",
            ));
        }
        sqlx::query(
            "INSERT INTO spatial.ogc_publications
                 (organization_id, project_id, layer_id, published_by_actor_id, published_at)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(layer_id)
        .bind(read.actor_id())
        .bind(Timestamp::now())
        .execute(&mut **read.transaction())
        .await
        .map_err(db_error)?;
    } else {
        sqlx::query(
            "DELETE FROM spatial.ogc_publications
             WHERE organization_id = $1 AND project_id = $2 AND layer_id = $3",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(layer_id)
        .execute(&mut **read.transaction())
        .await
        .map_err(db_error)?;
    }
    let actor_type = read.actor_type();
    let actor_id = read.actor_id();
    let display = read.display_or(actor_display).to_owned();
    sqlx::query(
        "INSERT INTO audit.audit_events (
             id, organization_id, actor_type, actor_id, actor_display_snapshot,
             action, resource_type, resource_id, outcome, metadata, created_at
         ) VALUES ($1, $2, $3, $4, $5, 'ogc_publication.update', 'layer', $6, 'success', $7, $8)",
    )
    .bind(Uuid::new_v4())
    .bind(organization_id)
    .bind(actor_type)
    .bind(actor_id)
    .bind(display)
    .bind(layer_id)
    .bind(json!({"project_id": project_id.to_string(), "published": published}))
    .bind(Timestamp::now())
    .execute(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    Ok(())
}
