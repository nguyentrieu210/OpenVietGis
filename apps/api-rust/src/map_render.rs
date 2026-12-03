//! Revision-pinned map presentation routes for viewport, display extent and
//! vector tiles. MLT is opt-in.

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use ovg_core::AppError;
use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
use ovg_storage::viewport::{ReadPins, ViewportBounds, MAX_TILE_ZOOM, MAX_VIEWPORT_FEATURES};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::catalog::{scope_as, ReadActor};
use crate::tile_cache::{TileCacheKey, TileCacheLookup, TileEncoding};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    const LAYER: &str = "/organizations/{organization_id}/projects/{project_id}/layers/{layer_id}";
    Router::new()
        .route(&format!("{LAYER}/viewport"), get(viewport))
        .route(&format!("{LAYER}/display-extent"), get(display_extent))
        .route(
            &format!("{LAYER}/tiles/{{z}}/{{x}}/{{tile}}"),
            get(vector_tile),
        )
}

type LayerPath = Result<Path<(Uuid, Uuid, Uuid)>, PathRejection>;
type TilePath = Result<Path<(Uuid, Uuid, Uuid, u32, u32, String)>, PathRejection>;

#[derive(Deserialize)]
struct PinQuery {
    content_revision: String,
    schema_revision: String,
}

#[derive(Deserialize)]
struct ViewportQuery {
    content_revision: String,
    schema_revision: String,
    west: f64,
    south: f64,
    east: f64,
    north: f64,
    #[serde(default = "default_viewport_limit")]
    limit: i64,
}

const fn default_viewport_limit() -> i64 {
    500
}

fn read_pins<'a>(
    content_revision: &'a str,
    schema_revision: &'a str,
) -> Result<ReadPins<'a>, RenderError> {
    let pins = ReadPins {
        content_revision,
        schema_revision,
    };
    pins.well_formed()
        .then_some(pins)
        .ok_or(RenderError::InvalidRequest)
}

async fn viewport(
    auth: ReadActor,
    State(state): State<AppState>,
    path: LayerPath,
    headers: HeaderMap,
    query: Result<Query<ViewportQuery>, QueryRejection>,
) -> Result<Response, RenderError> {
    let Path((organization_id, project_id, layer_id)) =
        path.map_err(|_| RenderError::InvalidRequest)?;
    let Query(query) = query.map_err(|_| RenderError::InvalidRequest)?;
    let pins = read_pins(&query.content_revision, &query.schema_revision)?;
    if !(1..=MAX_VIEWPORT_FEATURES).contains(&query.limit) {
        return Err(RenderError::InvalidRequest);
    }
    let bounds = ViewportBounds::new(query.west, query.south, query.east, query.north)
        .ok_or(RenderError::InvalidRequest)?;
    let mut read = project_read(&state, &auth, organization_id, project_id).await?;
    // Exact, explicit opt-in keeps existing Accept/JSON clients compatible.
    if headers.get(header::ACCEPT).and_then(|v| v.to_str().ok())
        == Some("application/vnd.apache.arrow.stream")
    {
        #[cfg(feature = "geoarrow-viewport-candidate")]
        {
            let body = read
                .viewport_arrow(layer_id, &pins, bounds, query.limit)
                .await?;
            read.commit().await?;
            return Ok((
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::CONTENT_TYPE, "application/vnd.apache.arrow.stream"),
                    (header::VARY, "Accept"),
                ],
                body,
            )
                .into_response());
        }
        #[cfg(not(feature = "geoarrow-viewport-candidate"))]
        {
            read.commit().await?;
            return Err(RenderError::UnsupportedFormat);
        }
    }
    let body = read
        .viewport_json(layer_id, &pins, bounds, query.limit)
        .await?;
    read.commit().await?;
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_TYPE, "application/json"),
            (header::VARY, "Accept"),
        ],
        body,
    )
        .into_response())
}

async fn display_extent(
    auth: ReadActor,
    State(state): State<AppState>,
    path: LayerPath,
    query: Result<Query<PinQuery>, QueryRejection>,
) -> Result<Response, RenderError> {
    let Path((organization_id, project_id, layer_id)) =
        path.map_err(|_| RenderError::InvalidRequest)?;
    let Query(query) = query.map_err(|_| RenderError::InvalidRequest)?;
    let pins = read_pins(&query.content_revision, &query.schema_revision)?;
    let mut read = project_read(&state, &auth, organization_id, project_id).await?;
    let body = read.display_extent(layer_id, &pins).await?;
    read.commit().await?;
    Ok(no_store(body))
}

/// `GET .../layers/{layer_id}/tiles/{z}/{x}/{y}.mvt`.
/// `.mlt` negotiates MapLibre Tiles in builds with `mlt-tiles-candidate`.
async fn vector_tile(
    auth: ReadActor,
    State(state): State<AppState>,
    path: TilePath,
    query: Result<Query<PinQuery>, QueryRejection>,
) -> Result<Response, RenderError> {
    // Rust-only route (no FastAPI counterpart): machine principals are not granted it.
    if !auth.is_human() {
        return Err(RenderError::Application(AppError::forbidden(
            "Vector tiles require human project access",
        )));
    }
    let Path((organization_id, project_id, layer_id, z, x, tile)) =
        path.map_err(|_| RenderError::InvalidRequest)?;
    let Query(query) = query.map_err(|_| RenderError::InvalidRequest)?;
    let pins = read_pins(&query.content_revision, &query.schema_revision)?;
    let (y, encoding) = match tile.split_once('.') {
        Some((y, "mvt")) => (y, TileEncoding::Mvt),
        Some((y, "mlt")) => (y, TileEncoding::Mlt),
        _ => return Err(RenderError::InvalidRequest),
    };
    let y: u32 = y.parse().map_err(|_| RenderError::InvalidRequest)?;
    if z > MAX_TILE_ZOOM || x >= 1 << z || y >= 1 << z {
        return Err(RenderError::InvalidRequest);
    }
    if encoding == TileEncoding::Mlt && !cfg!(feature = "mlt-tiles-candidate") {
        return Err(RenderError::Application(AppError::validation(
            "UNSUPPORTED_TILE_ENCODING",
            "MapLibre Tiles are not supported; request .mvt.",
        )));
    }
    // Bound total time spent joining a flight, even if its leader stalls or
    // successive leaders fail. Do not bypass the same flight and stampede DB.
    let wait_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        // Authorization is intentionally opened before any cache lookup.  A
        // waiter releases its transaction, waits, then loops through this same
        // authorization path again before consuming the completed entry.
        let mut read = project_read(&state, &auth, organization_id, project_id).await?;
        let Some(cache_scope) = read.tile_cache_scope(layer_id, &pins).await? else {
            let (body, complete) = read_tile(read, layer_id, &pins, [z, x, y], encoding).await?;
            return Ok(tile_response(body.into(), complete, encoding));
        };
        let key = TileCacheKey::authorized(
            cache_scope,
            pins.content_revision,
            pins.schema_revision,
            z,
            x,
            y,
            encoding,
        );
        match state.tile_cache.lookup_or_reserve(key) {
            TileCacheLookup::Hit(value) => {
                read.commit().await?;
                return Ok(tile_response(value.body, value.complete, encoding));
            }
            TileCacheLookup::Wait(mut completion) => {
                read.commit().await?;
                if tokio::time::Instant::now() >= wait_deadline
                    || tokio::time::timeout_at(wait_deadline, completion.changed())
                        .await
                        .is_err()
                {
                    return Err(AppError::service_unavailable(
                        "TILE_CACHE_WAIT_TIMEOUT",
                        "tile generation is temporarily busy",
                    )
                    .into());
                }
            }
            TileCacheLookup::Bypass => {
                let (body, complete) =
                    read_tile(read, layer_id, &pins, [z, x, y], encoding).await?;
                return Ok(tile_response(body.into(), complete, encoding));
            }
            TileCacheLookup::Leader(lease) => {
                let (body, complete) =
                    read_tile(read, layer_id, &pins, [z, x, y], encoding).await?;
                let value = lease.finish(body, complete);
                return Ok(tile_response(value.body, value.complete, encoding));
            }
        }
    }
}

/// One bounded tile in the requested encoding. The authorized transaction ends
/// before any in-process encoding.
#[cfg_attr(not(feature = "mlt-tiles-candidate"), allow(unused_variables))]
async fn read_tile(
    mut read: ProjectRead<'_>,
    layer_id: Uuid,
    pins: &ReadPins<'_>,
    [z, x, y]: [u32; 3],
    encoding: TileEncoding,
) -> Result<(Vec<u8>, bool), AppError> {
    #[cfg(feature = "mlt-tiles-candidate")]
    if encoding == TileEncoding::Mlt {
        let (records, complete) = read.vector_tile_records(layer_id, pins, z, x, y).await?;
        read.commit().await?;
        return Ok((mlt_encoder::encode(records).await?, complete));
    }
    let tile = read.vector_tile(layer_id, pins, z, x, y).await?;
    read.commit().await?;
    Ok(tile)
}

#[cfg(feature = "mlt-tiles-candidate")]
mod mlt_encoder {
    use ovg_core::AppError;
    use ovg_native_accelerator_candidates::mlt;
    use ovg_storage::viewport::{TileRecordRow, MAX_TILE_FEATURES};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use tokio::task::JoinHandle;

    struct Encoding {
        cancelled: Arc<AtomicBool>,
        worker: JoinHandle<Result<Vec<u8>, &'static str>>,
    }

    impl Drop for Encoding {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
            // This also removes work that has not started. Active encoders
            // observe the flag at their next cancellation point.
            self.worker.abort();
        }
    }

    /// Encode the clipped and quantized records directly from PostGIS.
    pub(super) async fn encode(records: Vec<TileRecordRow>) -> Result<Vec<u8>, AppError> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let worker = tokio::task::spawn_blocking(move || encode_records(records, &flag));
        let mut encoding = Encoding { cancelled, worker };
        (&mut encoding.worker)
            .await
            .map_err(|_| AppError::internal("MLT encoder task failed"))?
            .map_err(|code| {
                tracing::warn!(code, "MLT tile encoding failed");
                AppError::service_unavailable(
                    "MAP_READ_UNAVAILABLE",
                    "Map read unavailable; retry.",
                )
            })
    }

    fn encode_records(
        records: Vec<TileRecordRow>,
        cancelled: &AtomicBool,
    ) -> Result<Vec<u8>, &'static str> {
        let mut geometry = Vec::with_capacity(records.len());
        for record in records {
            if cancelled.load(Ordering::Acquire) {
                return Err("CANCELLED");
            }
            let parsed = ovg_spatial::parse_xy_wkb(&record.wkb, &Default::default())
                .map_err(|_| "INVALID_GEOMETRY")?;
            geometry.push((record.feature_id, mlt::tile_space(parsed.geometry)?));
        }
        mlt::encode_records(
            "features",
            "feature_id",
            MAX_TILE_FEATURES as usize,
            geometry,
            cancelled,
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn dropping_encoding_notifies_a_running_worker() {
            let cancelled = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&cancelled);
            let (started, running) = tokio::sync::oneshot::channel();
            let (release, wait) = tokio::sync::oneshot::channel();
            let (finished, result) = tokio::sync::oneshot::channel();
            let worker = tokio::task::spawn_blocking(move || {
                started.send(()).unwrap();
                wait.blocking_recv().unwrap();
                let records = vec![TileRecordRow {
                    feature_id: "point".to_owned(),
                    wkb: Vec::new(),
                }];
                let outcome = encode_records(records, &flag);
                let observed = outcome.as_ref().map(|_| ()).map_err(|code| *code);
                finished.send(observed).unwrap();
                outcome
            });
            running.await.unwrap();
            let encoding = Encoding { cancelled, worker };
            drop(encoding);
            release.send(()).unwrap();
            assert_eq!(result.await.unwrap(), Err("CANCELLED"));
        }
    }
}

fn tile_response(body: axum::body::Bytes, complete: bool, encoding: TileEncoding) -> Response {
    let content_type = match encoding {
        TileEncoding::Mvt => "application/vnd.mapbox-vector-tile",
        TileEncoding::Mlt => "application/vnd.maplibre-vector-tile",
    };
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, "private, no-store"),
        (
            HeaderName::from_static("x-openvietgis-tile-complete"),
            if complete { "true" } else { "false" },
        ),
    ];
    (headers, body).into_response()
}

fn no_store(body: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

async fn project_read<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    organization_id: Uuid,
    project_id: Uuid,
) -> Result<ProjectRead<'a>, AppError> {
    // Feature reads stay open to GIS-scoped actors; row RLS narrows the features.
    scope_as(
        state,
        auth,
        organization_id,
        project_id,
        ProjectReadPolicy::LayerAcl,
    )
    .await
}

enum RenderError {
    InvalidRequest,
    #[cfg(not(feature = "geoarrow-viewport-candidate"))]
    UnsupportedFormat,
    Application(AppError),
}

impl From<AppError> for RenderError {
    fn from(error: AppError) -> Self {
        Self::Application(error)
    }
}

impl IntoResponse for RenderError {
    fn into_response(self) -> Response {
        #[cfg(not(feature = "geoarrow-viewport-candidate"))]
        if matches!(&self, Self::UnsupportedFormat) {
            return (
                StatusCode::NOT_ACCEPTABLE,
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::VARY, "Accept"),
                ],
                Json(json!({"detail": "Arrow viewport representation is not supported"})),
            )
                .into_response();
        }
        let Self::Application(error) = self else {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "detail": [{"loc": [], "msg": "invalid request payload", "type": "value_error"}]
                })),
            )
                .into_response();
        };
        if let AppError::Internal { internal_detail } = &error {
            tracing::error!(detail = %internal_detail, "map render request failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response();
        }
        let status =
            StatusCode::from_u16(error.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        // FastAPI renders spatial domain errors as {code, detail}; tenancy ones as {detail}.
        let coded = matches!(
            error,
            AppError::Conflict { .. }
                | AppError::Validation { .. }
                | AppError::ServiceUnavailable { .. }
        );
        let body = if coded {
            json!({"code": error.code(), "detail": error.to_string()})
        } else {
            json!({"detail": error.to_string()})
        };
        (status, Json(body)).into_response()
    }
}
