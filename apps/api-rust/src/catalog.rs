//! Scoped spatial catalog routes matching the existing FastAPI wire.

use axum::body::Bytes;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::{header, request::Parts, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use ovg_core::crs::reference_registry_wire;
use ovg_core::AppError;
use ovg_spatial::transform::{project_native_vn2000, Coord2D, NATIVE_VN2000_ZONES};
use ovg_storage::catalog::{FeatureRequest, MapSaveIntent, ProjectRead, ProjectReadPolicy};
use ovg_storage::editing::{authenticate_service, domain::py_strip};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::identity::{require_csrf, HumanSession, IdentityError};
use crate::AppState;

pub fn router() -> Router<AppState> {
    const PROJECT: &str = "/organizations/{organization_id}/projects/{project_id}";
    Router::new()
        .route(&format!("{PROJECT}/map"), get(get_map).put(save_map))
        .route(&format!("{PROJECT}/map/history"), get(map_history))
        .route(
            &format!("{PROJECT}/map/operations/{{operation_id}}"),
            get(map_operation),
        )
        .route(&format!("{PROJECT}/layers"), get(list_layers))
        .route(&format!("{PROJECT}/layers/{{layer_id}}"), get(get_layer))
        .route(&format!("{PROJECT}/spatial/sources"), get(list_sources))
        .route(&format!("{PROJECT}/spatial/changes"), get(list_changes))
        .route(
            &format!("{PROJECT}/spatial/sources/{{source_id}}"),
            get(get_source),
        )
        .route(
            &format!("{PROJECT}/spatial/crs-profiles"),
            get(list_crs_profiles),
        )
        .route(
            &format!("{PROJECT}/spatial/vn2000-projections"),
            get(list_native_vn2000).post(convert_native_vn2000),
        )
        .route(
            &format!("{PROJECT}/layers/{{layer_id}}/features"),
            get(page_features),
        )
        .route(
            &format!("{PROJECT}/layers/{{layer_id}}/features/{{feature_id}}"),
            get(get_feature),
        )
        .merge(crate::catalog_write::router())
}

/// Raw feature-read query; validated like the FastAPI parameter declarations.
#[derive(Deserialize)]
struct FeatureQuery {
    content_revision: Option<String>,
    schema_revision: Option<String>,
    include_geometry: Option<String>,
    response_crs: Option<String>,
    after_feature_id: Option<String>,
    limit: Option<String>,
}

impl FeatureQuery {
    fn request(&self, layer_id: Uuid) -> Result<FeatureRequest<'_>, CatalogError> {
        let include_geometry = match self
            .include_geometry
            .as_deref()
            .map(str::to_ascii_lowercase)
        {
            None => true,
            Some(value) => match value.as_str() {
                "1" | "true" | "t" | "yes" | "y" | "on" => true,
                "0" | "false" | "f" | "no" | "n" | "off" => false,
                _ => return Err(CatalogError::InvalidRequest),
            },
        };
        let response_crs = self
            .response_crs
            .as_deref()
            .map(|value| {
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|code| (1..=2_147_483_647).contains(code))
                    .ok_or(CatalogError::InvalidRequest)
            })
            .transpose()?;
        Ok(FeatureRequest {
            layer_id,
            content_revision: pin(&self.content_revision)?,
            schema_revision: pin(&self.schema_revision)?,
            include_geometry,
            response_crs,
        })
    }

    fn page(&self) -> Result<(Option<&str>, usize), CatalogError> {
        let after = self
            .after_feature_id
            .as_deref()
            .map(|value| feature_id(value).ok_or(CatalogError::InvalidRequest))
            .transpose()?;
        let limit = match self.limit.as_deref() {
            None => 100,
            Some(value) => value
                .parse::<usize>()
                .ok()
                .filter(|limit| (1..=1000).contains(limit))
                .ok_or(CatalogError::InvalidRequest)?,
        };
        Ok((after, limit))
    }
}

/// Read pins are lowercase SHA-256 hex digests.
fn pin(value: &Option<String>) -> Result<&str, CatalogError> {
    value
        .as_deref()
        .filter(|pin| {
            pin.len() == 64 && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .ok_or(CatalogError::InvalidRequest)
}

/// Stable feature IDs: 1..=128 characters of `[A-Za-z0-9_-]`.
fn feature_id(value: &str) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then_some(value)
}

async fn page_features(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid, Uuid)>, PathRejection>,
    query: Result<Query<FeatureQuery>, QueryRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id, layer_id)) =
        path.map_err(|_| CatalogError::InvalidRequest)?;
    // Membership is resolved before parameter validation, like the FastAPI guard.
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::LayerAcl,
    )
    .await?;
    let Query(query) = query.map_err(|_| CatalogError::InvalidRequest)?;
    let request = query.request(layer_id)?;
    let (after, limit) = query.page()?;
    let result = read
        .feature_page(&request, after, limit)
        .await
        .map_err(CatalogError::spatial)?;
    read.commit().await?;
    Ok(Json(result))
}

async fn get_feature(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid, Uuid, String)>, PathRejection>,
    query: Result<Query<FeatureQuery>, QueryRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id, layer_id, feature)) =
        path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::LayerAcl,
    )
    .await?;
    let Query(query) = query.map_err(|_| CatalogError::InvalidRequest)?;
    let feature = feature_id(&feature).ok_or(CatalogError::InvalidRequest)?;
    let request = query.request(layer_id)?;
    let result = read
        .feature_detail(&request, feature)
        .await
        .map_err(CatalogError::spatial)?;
    read.commit().await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
struct PageQuery {
    #[serde(default = "default_limit")]
    limit: usize,
    after_id: Option<Uuid>,
}

const fn default_limit() -> usize {
    100
}

async fn list_layers(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    page: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let Query(page) = page.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::LayerAcl,
    )
    .await?;
    let result = read.list_layers(page.after_id, page.limit).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn get_layer(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid, Uuid)>, PathRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id, layer_id)) =
        path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::LayerAcl,
    )
    .await?;
    let result = read.get_layer(layer_id).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn list_sources(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    page: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let Query(page) = page.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let result = read.list_sources(page.after_id, page.limit).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn list_changes(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    page: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let Query(page) = page.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let result = read.list_changes(page.after_id, page.limit).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn get_source(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid, Uuid)>, PathRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id, source_id)) =
        path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let result = read.get_source(source_id).await?;
    read.commit().await?;
    Ok(Json(result))
}

async fn list_crs_profiles(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
) -> Result<Json<Value>, CatalogError> {
    let Path((organization_id, project_id)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let result = reference_registry_wire(organization_id, project_id);
    read.commit().await?;
    Ok(Json(result))
}

async fn list_native_vn2000(
    auth: HumanSession,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
) -> Result<Response, CatalogError> {
    let Path((org, project)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let read = project_read(&state, &auth, org, project, ProjectReadPolicy::Unrestricted).await?;
    read.commit().await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "organization_id":org,"project_id":project,"datum":"VN-2000",
            "geographic_code":4756,"zones":NATIVE_VN2000_ZONES,
            "scope":"mathematical_same_datum_projection_only"
        })),
    )
        .into_response())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeVn2000Request {
    source_epsg: u32,
    target_epsg: u32,
    acknowledge_native_datum: bool,
    coordinates: Vec<Coord2D>,
}
async fn convert_native_vn2000(
    auth: HumanSession,
    State(state): State<AppState>,
    headers: HeaderMap,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    body: Bytes,
) -> Result<Response, CatalogError> {
    require_csrf(&state, &auth, &headers).map_err(CatalogError::Identity)?;
    let Path((org, project)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let read = project_read(&state, &auth, org, project, ProjectReadPolicy::Unrestricted).await?;
    if body.len() > 32768 {
        return Err(CatalogError::InvalidRequest);
    }
    let req: NativeVn2000Request =
        serde_json::from_slice(&body).map_err(|_| CatalogError::InvalidRequest)?;
    if !req.acknowledge_native_datum || req.coordinates.is_empty() || req.coordinates.len() > 256 {
        return Err(CatalogError::InvalidRequest);
    }
    let coordinates = req
        .coordinates
        .into_iter()
        .map(|point| project_native_vn2000(req.source_epsg, req.target_epsg, point))
        .collect::<Result<Vec<_>, _>>()?;
    read.commit().await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "organization_id":org,"project_id":project,"source_epsg":req.source_epsg,
            "target_epsg":req.target_epsg,"coordinates":coordinates,
            "scope":"mathematical_same_datum_projection_only"
        })),
    )
        .into_response())
}

async fn get_map(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
) -> Result<Response, CatalogError> {
    let Path((org, project)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(&state, &auth, org, project, ProjectReadPolicy::LayerAcl).await?;
    let value = read.get_map().await?;
    read.commit().await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

async fn save_map(
    auth: ReadActor,
    State(state): State<AppState>,
    headers: HeaderMap,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    body: Bytes,
) -> Result<Response, CatalogError> {
    csrf_as(&state, &auth, &headers)?;
    let Path((org, project)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        org,
        project,
        ProjectReadPolicy::UnrestrictedEdit,
    )
    .await?;
    let intent = MapSaveIntent::parse(&body).map_err(CatalogError::spatial)?;
    let value = read
        .save_map(&intent, auth.display_name())
        .await
        .map_err(CatalogError::spatial)?;
    read.commit().await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

#[derive(Deserialize)]
struct MapHistoryQuery {
    after_revision: Option<i64>,
    limit: Option<usize>,
}

async fn map_history(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
    query: Result<Query<MapHistoryQuery>, QueryRejection>,
) -> Result<Response, CatalogError> {
    let Path((org, project)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(&state, &auth, org, project, ProjectReadPolicy::Unrestricted).await?;
    let Query(query) = query.map_err(|_| CatalogError::InvalidRequest)?;
    let value = read
        .map_history(query.after_revision, query.limit.unwrap_or(50))
        .await?;
    read.commit().await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

async fn map_operation(
    auth: ReadActor,
    State(state): State<AppState>,
    path: Result<Path<(Uuid, Uuid, Uuid)>, PathRejection>,
) -> Result<Response, CatalogError> {
    let Path((org, project, operation)) = path.map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = read_as(
        &state,
        &auth,
        org,
        project,
        ProjectReadPolicy::UnrestrictedEdit,
    )
    .await?;
    let value = read.map_operation(operation).await?;
    read.commit().await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

/// Cookie browser session or service-principal bearer, like FastAPI `authenticate_request`.
/// A bearer is verified in `read_as`, where the organization is known; it never falls back
/// to a cookie.
pub(crate) enum ReadActor {
    Human(HumanSession),
    Bearer(String),
}

impl FromRequestParts<AppState> for ReadActor {
    type Rejection = IdentityError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .filter(|value| {
                value
                    .get(..7)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
            })
            .map(|value| py_strip(&value[7..]).to_owned());
        match bearer {
            Some(raw) => Ok(Self::Bearer(raw)),
            None => HumanSession::from_request_parts(parts, state)
                .await
                .map(Self::Human),
        }
    }
}

impl ReadActor {
    /// Browser display name; a service principal's name is read from its own row in storage.
    pub(crate) fn display_name(&self) -> &str {
        match self {
            Self::Human(human) => human.display_name(),
            Self::Bearer(_) => "",
        }
    }
}

impl ReadActor {
    pub(crate) fn is_human(&self) -> bool {
        matches!(self, Self::Human(_))
    }

    /// Python `verify_request_csrf` as a flag, for modules with their own error envelope.
    pub(crate) fn csrf_ok(&self, state: &AppState, headers: &HeaderMap) -> bool {
        match self {
            Self::Human(human) => {
                let candidate = headers
                    .get("x-openvietgis-csrf")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default();
                !candidate.is_empty()
                    && state
                        .config
                        .csrf_secret
                        .as_deref()
                        .is_some_and(|secret| human.csrf_matches(candidate, secret))
            }
            Self::Bearer(_) => true,
        }
    }
}

/// `read_as` for modules that map storage failures to `AppError` themselves.
pub(crate) async fn scope_as<'a>(
    state: &'a AppState,
    actor: &ReadActor,
    organization_id: Uuid,
    project_id: Uuid,
    policy: ProjectReadPolicy,
) -> Result<ProjectRead<'a>, AppError> {
    let pool = state.db_pool.as_ref().ok_or_else(|| {
        AppError::service_unavailable("DATABASE_UNAVAILABLE", "database unavailable")
    })?;
    match actor {
        ReadActor::Human(human) => {
            ProjectRead::begin(
                pool,
                organization_id,
                project_id,
                human.actor_id(),
                human.session_id(),
                policy,
            )
            .await
        }
        ReadActor::Bearer(raw) => {
            let service = authenticate_service(pool, organization_id, raw)
                .await
                .map_err(|error| match error {
                    ovg_storage::editing::EditError::Detail(401, message) => {
                        AppError::unauthorized(message)
                    }
                    ovg_storage::editing::EditError::Detail(_, message)
                    | ovg_storage::editing::EditError::Internal(message) => {
                        AppError::internal(message)
                    }
                    _ => AppError::unauthorized("invalid service credential"),
                })?;
            ProjectRead::begin_service(pool, organization_id, project_id, &service, policy).await
        }
    }
}

/// Python `verify_request_csrf`: only a cookie session carries CSRF; bearers skip it.
pub(crate) fn csrf_as(
    state: &AppState,
    actor: &ReadActor,
    headers: &HeaderMap,
) -> Result<(), CatalogError> {
    match actor {
        ReadActor::Human(human) => {
            require_csrf(state, human, headers).map_err(CatalogError::Identity)
        }
        ReadActor::Bearer(_) => Ok(()),
    }
}

pub(crate) async fn read_as<'a>(
    state: &'a AppState,
    actor: &ReadActor,
    organization_id: Uuid,
    project_id: Uuid,
    policy: ProjectReadPolicy,
) -> Result<ProjectRead<'a>, CatalogError> {
    let raw = match actor {
        ReadActor::Human(human) => {
            return project_read(state, human, organization_id, project_id, policy).await
        }
        ReadActor::Bearer(raw) => raw,
    };
    let pool = state.db_pool.as_ref().ok_or_else(|| {
        AppError::service_unavailable("DATABASE_UNAVAILABLE", "database unavailable")
    })?;
    let service = authenticate_service(pool, organization_id, raw)
        .await
        .map_err(crate::catalog_write::edit_to_catalog_error)?;
    ProjectRead::begin_service(pool, organization_id, project_id, &service, policy)
        .await
        .map_err(CatalogError::spatial)
}

pub(crate) async fn project_read<'a>(
    state: &'a AppState,
    auth: &HumanSession,
    organization_id: Uuid,
    project_id: Uuid,
    policy: ProjectReadPolicy,
) -> Result<ProjectRead<'a>, CatalogError> {
    let pool = state.db_pool.as_ref().ok_or_else(|| {
        AppError::service_unavailable("DATABASE_UNAVAILABLE", "database unavailable")
    })?;
    ProjectRead::begin(
        pool,
        organization_id,
        project_id,
        auth.actor_id(),
        auth.session_id(),
        policy,
    )
    .await
    .map_err(CatalogError::spatial)
}

pub(crate) enum CatalogError {
    InvalidRequest,
    Identity(IdentityError),
    /// Fixed spatial descriptions rendered as `{"code", "detail"}`.
    Spatial(StatusCode, &'static str, String),
    /// Fixed HTTP detail rendered as `{"detail": ...}`.
    Detail(StatusCode, String),
    Application(AppError),
}

/// Spatial error codes with a fixed public description in the reference API.
const SPATIAL_CODES: [&str; 19] = [
    "STALE_MAP_REVISION",
    "OPERATION_INTENT_CONFLICT",
    "NO_CHANGES",
    "MAP_REFERENCE_UNAVAILABLE",
    "INVALID_MAP_REQUEST",
    "PROJECT_NOT_WRITABLE",
    "SOURCE_NOT_READY",
    "STALE_READ_PIN",
    "INVALID_CURSOR",
    "UNSUPPORTED_CRS",
    "UNSUPPORTED_TRANSFORMATION",
    "TRANSFORMATION_OUT_OF_AREA",
    "TRANSFORMATION_UNAVAILABLE",
    "STALE_CATALOG_REVISION",
    "STALE_LAYER_REVISION",
    "SOURCE_ALREADY_REGISTERED",
    "ACTIVE_LAYER_DEPENDENCIES",
    "UNKNOWN_REFERENCE_KEY",
    "CRS_CORRECTION_UNVERIFIED",
];

impl CatalogError {
    pub(crate) fn spatial(error: AppError) -> Self {
        match error {
            AppError::Conflict { code, message, .. }
                if code == ovg_storage::catalog::DETAIL_CODE =>
            {
                Self::Detail(StatusCode::CONFLICT, message)
            }
            AppError::Validation { code, message, .. }
                if code == ovg_storage::catalog::DETAIL_CODE =>
            {
                Self::Detail(StatusCode::UNPROCESSABLE_ENTITY, message)
            }
            AppError::Conflict { code, message, .. } if SPATIAL_CODES.contains(&code) => {
                Self::Spatial(StatusCode::CONFLICT, code, message)
            }
            AppError::Validation { code, message, .. } if SPATIAL_CODES.contains(&code) => {
                Self::Spatial(StatusCode::UNPROCESSABLE_ENTITY, code, message)
            }
            error => error.into(),
        }
    }
}

impl From<AppError> for CatalogError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Validation { .. } => Self::InvalidRequest,
            error => Self::Application(error),
        }
    }
}

impl IntoResponse for CatalogError {
    fn into_response(self) -> Response {
        match self {
            Self::Identity(error) => error.into_response(),
            Self::InvalidRequest => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "detail": [{"loc": [], "msg": "invalid request payload", "type": "value_error"}]
                })),
            )
                .into_response(),
            Self::Spatial(status, code, detail) => {
                (status, Json(json!({"code": code, "detail": detail}))).into_response()
            }
            Self::Detail(status, detail) => {
                (status, Json(json!({"detail": detail}))).into_response()
            }
            Self::Application(error) => {
                if let AppError::Internal { internal_detail } = &error {
                    tracing::error!(detail = %internal_detail, "catalog request failed");
                    return (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
                        .into_response();
                }
                let status = StatusCode::from_u16(error.status_code())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                (status, Json(json!({"detail": error.to_string()}))).into_response()
            }
        }
    }
}
