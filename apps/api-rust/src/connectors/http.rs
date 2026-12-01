//! E12 integration-hub HTTP catalog.

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::routing::get;
use axum::{Json, Router};
use ovg_storage::catalog::ProjectReadPolicy;
use ovg_storage::integration_hub::{self, EffectiveProjectLevel};
use serde_json::{json, Value};
use uuid::Uuid;

use super::catalog::{get_adapter, serialize_adapter, PermissionLevel, ADAPTERS};
use super::profile::{connection_profile, execution_status, serialize_layer};
use crate::catalog::{project_read, CatalogError};
use crate::catalog_write::edit_to_catalog_error;
use crate::edit_auth::{self, Actor, Failure};
use crate::AppState;
use ovg_storage::editing::{Guard, Permission};
use ovg_storage::integration_hub::{IntegrationCatalogContext, LayerAccessRow};

fn auth_error(e: Failure) -> CatalogError {
    match e {
        Failure::Edit(e) => edit_to_catalog_error(e),
        Failure::Identity(e) => CatalogError::Identity(*e),
    }
}
async fn actor(state: &AppState, req: Request, org: Uuid) -> Result<Actor, CatalogError> {
    let (mut parts, _) = req.into_parts();
    edit_auth::authenticate_actor(state, &mut parts, &org.to_string())
        .await
        .map_err(auth_error)
}
async fn catalog_data(
    state: &AppState,
    actor: &Actor,
    org: Uuid,
    project: Uuid,
    list_layers: bool,
) -> Result<(IntegrationCatalogContext, Vec<LayerAccessRow>), CatalogError> {
    if let Actor::Human(auth) = actor {
        let mut read = project_read(state, auth, org, project, ProjectReadPolicy::LayerAcl).await?;
        let context = integration_hub::catalog_context(&mut read, auth.actor_id()).await?;
        let layers = if list_layers {
            integration_hub::accessible_layers(&mut read, context.scoped_access).await?
        } else {
            Vec::new()
        };
        read.commit().await?;
        return Ok((context, layers));
    }
    let mut scope = edit_auth::open(
        state,
        actor,
        &org.to_string(),
        &project.to_string(),
        Guard::ReadScopedAllowed,
    )
    .await
    .map_err(auth_error)?
    .ok_or(CatalogError::InvalidRequest)?;
    scope
        .authorize(Permission::Read)
        .await
        .map_err(edit_to_catalog_error)?;
    let level = if scope
        .granted(Permission::Manage)
        .await
        .map_err(edit_to_catalog_error)?
    {
        EffectiveProjectLevel::Manage
    } else if scope
        .granted(Permission::Edit)
        .await
        .map_err(edit_to_catalog_error)?
    {
        EffectiveProjectLevel::Edit
    } else {
        EffectiveProjectLevel::Read
    };
    let context = IntegrationCatalogContext {
        level,
        scoped_access: scope.is_scoped(),
    };
    let layers = if list_layers {
        integration_hub::accessible_service_layers(&mut scope).await?
    } else {
        Vec::new()
    };
    scope.commit().await.map_err(edit_to_catalog_error)?;
    Ok((context, layers))
}

const BASE: &str = "/organizations/{organization_id}/projects/{project_id}/integration-hub";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/catalog"), get(read_catalog))
        .route(
            &format!("{BASE}/adapters/{{adapter_key}}"),
            get(read_adapter_profile),
        )
        .merge(super::bindings::router())
        .merge(super::transfer::router())
}

fn permission(level: EffectiveProjectLevel) -> PermissionLevel {
    match level {
        EffectiveProjectLevel::Read => PermissionLevel::Read,
        EffectiveProjectLevel::Edit => PermissionLevel::Edit,
        EffectiveProjectLevel::Manage => PermissionLevel::Manage,
    }
}

async fn read_adapter_profile(
    State(state): State<AppState>,
    Path((organization_id, project_id, adapter_key)): Path<(Uuid, Uuid, String)>,
    request: Request,
) -> Result<(HeaderMap, Json<Value>), CatalogError> {
    let actor = actor(&state, request, organization_id).await?;
    let adapter = get_adapter(&adapter_key).ok_or_else(|| {
        CatalogError::Application(ovg_core::AppError::not_found(
            "Integration adapter not found.",
        ))
    })?;
    let connection = connection_profile(
        adapter.key,
        &organization_id.to_string(),
        &project_id.to_string(),
    );
    let (context, rows) = catalog_data(
        &state,
        &actor,
        organization_id,
        project_id,
        connection.is_some(),
    )
    .await?;
    let layers: Vec<_> = rows.iter().map(serialize_layer).collect();
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((
        headers,
        Json(json!({
            "schema_version": 1,
            "organization_id": organization_id,
            "project_id": project_id,
            "scoped_access": context.scoped_access,
            "default_write_policy": "deny",
            "adapter": serialize_adapter(adapter, permission(context.level)),
            "execution_status": execution_status(adapter),
            "connection_profile": connection,
            "layers": layers,
        })),
    ))
}

async fn read_catalog(
    State(state): State<AppState>,
    Path((organization_id, project_id)): Path<(Uuid, Uuid)>,
    request: Request,
) -> Result<(HeaderMap, Json<Value>), CatalogError> {
    let actor = actor(&state, request, organization_id).await?;
    // Unlike raster/CAD, the catalog is deliberately visible to GIS-scoped
    // actors and reports that fact to the client.
    let (context, _) = catalog_data(&state, &actor, organization_id, project_id, false).await?;
    let permission = permission(context.level);
    let adapters = ADAPTERS
        .iter()
        .map(|adapter| serialize_adapter(adapter, permission))
        .collect::<Vec<_>>();

    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((
        headers,
        Json(json!({
            "schema_version": 1,
            "organization_id": organization_id,
            "project_id": project_id,
            "mode": "catalog_read_only",
            "scoped_access": context.scoped_access,
            "default_write_policy": "deny",
            "adapters": adapters,
        })),
    ))
}
