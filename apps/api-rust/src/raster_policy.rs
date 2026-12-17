//! E09 Rust-native raster control-plane validation.
//!
//! GDAL/PROJ remain worker engines. This module owns bounded OpenVietGIS request
//! semantics before any raster bytes or worker process are touched.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use ovg_core::AppError;
use ovg_storage::catalog::ProjectReadPolicy;
use ovg_storage::raster;
use ovg_storage::transfers::TransferError;
use serde_json::Value;
use uuid::Uuid;

use crate::catalog::{csrf_as, read_as, CatalogError, ReadActor};
use crate::AppState;

const BASE: &str = "/organizations/{organization_id}/projects/{project_id}/raster";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .merge(crate::raster_compute::router())
        .route(&format!("{BASE}/layers"), get(list_raster_layers))
        .route(
            &format!("{BASE}/layers/{{layer_id}}"),
            delete(delete_raster_layer),
        )
        .route(
            &format!("{BASE}/layers/{{layer_id}}/tiles/{{z}}/{{x}}/{{tile}}"),
            get(raster_tile),
        )
        .route(
            &format!("{BASE}/layers/{{layer_id}}/tilejson"),
            get(raster_tilejson),
        )
        .route(
            &format!("{BASE}/layers/{{layer_id}}/file"),
            get(raster_file),
        )
}

async fn list_raster_layers(
    State(state): State<AppState>,
    auth: ReadActor,
    Path((organization_id, project_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, CatalogError> {
    // The Python raster_scope rejects GIS-scoped actors; unrestricted read
    // reproduces that fail-closed boundary before raster table access.
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let mut result = raster::list_layers(&mut read)
        .await
        .map_err(CatalogError::Application)?;
    read.commit().await.map_err(CatalogError::Application)?;
    // WebP tiles are read from Cloud storage: with Cloud off, clients keep the PNG tiles.
    if !state.config.cloud_uploads_candidate {
        for item in result["items"].as_array_mut().into_iter().flatten() {
            if let Some(item) = item.as_object_mut() {
                item.remove("webp");
            }
        }
    }
    Ok(Json(result))
}

/// The one derived WebP archive of a cloud-backed layer (SPEC 103 FR-006).
pub(crate) const DERIVED_PMTILES: &str = "tiles.pmtiles";

/// `orgs/{org}/projects/{project}/artifacts/{layer}/v1/tiles.pmtiles`: derived from the layer,
/// so the database keeps only the pin (size, ETag).
pub(crate) fn derived_key(
    (organization_id, project_id): (Uuid, Uuid),
    layer_id: Uuid,
) -> Result<crate::transfers::object_s3::TenantKey, TransferError> {
    crate::transfers::object_s3::TenantKey::new(
        organization_id,
        project_id,
        layer_id,
        1,
        DERIVED_PMTILES,
    )
}

/// One WebP tile of the layer's pinned archive: the header and root directory, then the tile,
/// each a single `If-Match` range of the verified version. `None` when the tile is not there.
// shortcut: two provider reads per tile; cache the root per (layer, ETag) if latency matters.
async fn webp_tile(
    client: &crate::transfers::object_s3::S3Client,
    ids: (Uuid, Uuid),
    layer_id: Uuid,
    (bytes, etag): (i64, String),
    (z, x, y): (i32, i32, i32),
) -> Result<Option<Vec<u8>>, TransferError> {
    use crate::transfers::object_s3::{ObjectHead, MAX_RANGE_BYTES};
    let corrupt = || TransferError::internal("derived PMTiles archive is invalid");
    let key = derived_key(ids, layer_id)?;
    let object = ObjectHead {
        size: u64::try_from(bytes).map_err(|_| corrupt())?,
        etag: Some(etag),
    };
    let first = object.size.min(ovg_pmtiles::ROOT_LIMIT as u64) as u32;
    let first = client.read_range(&key, &object, 0, first).await?;
    let header = ovg_pmtiles::Header::decode(&first, object.size).map_err(|_| corrupt())?;
    let (offset, len) = (header.root.0 as usize, header.root.1 as usize);
    let entries =
        ovg_pmtiles::decode_directory(&first[offset..offset + len]).map_err(|_| corrupt())?;
    let id = ovg_pmtiles::tile_id(z as u8, x as u32, y as u32).map_err(|_| corrupt())?;
    let Some(entry) = ovg_pmtiles::find(&entries, id) else {
        return Ok(None);
    };
    let length = u32::try_from(entry.len)
        .ok()
        .filter(|length| *length <= MAX_RANGE_BYTES && entry.offset + entry.len <= header.tiles.1)
        .ok_or_else(corrupt)?;
    let tile = client
        .read_range(&key, &object, header.tiles.0 + entry.offset, length)
        .await?;
    Ok(Some(tile))
}

/// TileJSON 3.0 for the layer's WebP tiles, only while its archive is pinned and Cloud is on.
async fn raster_tilejson(
    State(state): State<AppState>,
    _: crate::transfers::CloudFlags,
    auth: ReadActor,
    Path((organization_id, project_id, layer_id)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Response, RasterHttpError> {
    // Hidden while Cloud is off (SPEC 103 SC-002); Rust-only, so machine principals are refused.
    if !state.config.cloud_uploads_candidate {
        return Err(RasterHttpError::NotFound("WebP tiles not available"));
    }
    if !auth.is_human() {
        return Err(RasterHttpError::Domain(AppError::forbidden(
            "TileJSON requires human project access",
        )));
    }
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .map_err(RasterHttpError::Access)?;
    let pin = raster::derived_pmtiles(&mut read, layer_id)
        .await
        .map_err(RasterHttpError::Domain)?;
    let layer = raster::metadata(&mut read, layer_id)
        .await
        .map_err(RasterHttpError::Domain)?;
    read.commit().await.map_err(RasterHttpError::Domain)?;
    let (Some(_), Some((name, metadata))) = (pin, layer) else {
        return Err(RasterHttpError::NotFound("WebP tiles not available"));
    };
    let tiles = format!(
        "{}/api/v1/organizations/{organization_id}/projects/{project_id}/raster/layers/{layer_id}/tiles/{{z}}/{{x}}/{{y}}.webp",
        state.config.api_public_base_url.trim_end_matches('/')
    );
    let tilejson = serde_json::json!({
        "tilejson": "3.0.0", "name": name, "scheme": "xyz", "format": "webp",
        "tiles": [tiles], "minzoom": metadata["webp"]["minzoom"],
        "maxzoom": metadata["webp"]["maxzoom"], "bounds": metadata["bounds"],
    });
    Ok((no_cache_headers(), Json(tilejson)).into_response())
}

fn no_cache_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers
}

async fn raster_tile(
    State(state): State<AppState>,
    auth: Result<ReadActor, crate::identity::IdentityError>,
    Path((organization_id, project_id, layer_id, z, x, tile)): Path<(
        Uuid,
        Uuid,
        Uuid,
        i32,
        i32,
        String,
    )>,
) -> Result<Response, RasterHttpError> {
    let (y, webp) = match tile.rsplit_once('.') {
        Some((y, "png")) => (y, false),
        Some((y, "webp")) => (y, true),
        _ => return Err(RasterHttpError::NotFound("Tile not found")),
    };
    let y = y
        .parse::<i32>()
        .map_err(|_| RasterHttpError::NotFound("Tile not found"))?;
    if !(0..=20).contains(&z) {
        return Err(RasterHttpError::NotFound("Tile not found"));
    }
    let limit = 1_i32 << z;
    if x < 0 || y < 0 || x >= limit || y >= limit {
        return Err(RasterHttpError::NotFound("Tile not found"));
    }
    // WebP tiles read the Cloud bucket (SPEC 103): hidden while Cloud is off, human sessions only.
    if webp && !state.config.cloud_uploads_candidate {
        return Err(RasterHttpError::NotFound("Tile not found"));
    }
    let auth = auth.map_err(|e| RasterHttpError::Access(CatalogError::Identity(e)))?;
    if webp && !auth.is_human() {
        return Err(RasterHttpError::Domain(AppError::forbidden(
            "WebP tiles require human project access",
        )));
    }

    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .map_err(RasterHttpError::Access)?;
    let image = if webp {
        let pin = raster::derived_pmtiles(&mut read, layer_id)
            .await
            .map_err(RasterHttpError::Domain)?;
        read.commit().await.map_err(RasterHttpError::Domain)?;
        match pin {
            Some(pin) => {
                let client = crate::transfers::object_client().map_err(RasterHttpError::Storage)?;
                let ids = (organization_id, project_id);
                webp_tile(&client, ids, layer_id, pin, (z, x, y))
                    .await
                    .map_err(RasterHttpError::Storage)?
            }
            None => None,
        }
    } else {
        let png = raster::tile(&mut read, layer_id, z, x, y)
            .await
            .map_err(RasterHttpError::Domain)?;
        read.commit().await.map_err(RasterHttpError::Domain)?;
        png
    };
    let Some(image) = image else {
        return Err(RasterHttpError::NotFound("Tile not found"));
    };

    let mut response = Response::new(Body::from(image));
    let kind = if webp { "image/webp" } else { "image/png" };
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    for (name, value) in no_cache_headers() {
        if let Some(name) = name {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(response)
}

fn parse_raster_byte_range(header: &str, size: i64) -> Option<(i64, i64)> {
    if size <= 0 || !header.starts_with("bytes=") {
        return None;
    }
    let raw = &header[6..];
    if raw.contains(',') {
        return None;
    }
    let (first, last) = raw.split_once('-')?;
    if first.len() > 19
        || last.len() > 19
        || (!first.is_empty() && !first.bytes().all(|b| b.is_ascii_digit()))
        || (!last.is_empty() && !last.bytes().all(|b| b.is_ascii_digit()))
        || (first.is_empty() && last.is_empty())
    {
        return None;
    }
    if first.is_empty() {
        let suffix = last.parse::<i64>().ok()?;
        if suffix == 0 {
            return None;
        }
        return Some(((size - suffix).max(0), size - 1));
    }
    let start = first.parse::<i64>().ok()?;
    let end = if last.is_empty() {
        size - 1
    } else {
        (last.parse::<i64>().ok()?).min(size - 1)
    };
    (start <= end).then_some((start, end))
}

async fn raster_file(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path((organization_id, project_id, layer_id)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Response, RasterHttpError> {
    let mut read = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .map_err(RasterHttpError::Access)?;

    let mut response_headers = no_cache_headers();
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"raster-{layer_id}.tif\""))
            .map_err(|_| RasterHttpError::Domain(AppError::internal("invalid raster filename")))?,
    );

    if let Some(source) = raster::cloud_source(&mut read, layer_id)
        .await
        .map_err(RasterHttpError::Domain)?
    {
        read.commit().await.map_err(RasterHttpError::Domain)?;
        // Switching Cloud off stops provider reads; the stored tiles keep rendering.
        if !state.config.cloud_uploads_candidate {
            return Err(RasterHttpError::NotFound("Raster file not available"));
        }
        return cloud_range(
            organization_id,
            project_id,
            source,
            headers.get(header::RANGE),
            response_headers,
        )
        .await;
    }

    if let Some(range) = headers.get(header::RANGE) {
        let range = range
            .to_str()
            .map_err(|_| RasterHttpError::RangeNotSatisfiable(None, response_headers.clone()))?;
        let size = raster::file_size(&mut read, layer_id)
            .await
            .map_err(RasterHttpError::Domain)?;
        let Some(size) = size else {
            read.commit().await.map_err(RasterHttpError::Domain)?;
            return Err(RasterHttpError::NotFound("Raster layer not found"));
        };
        let Some((start, end)) = parse_raster_byte_range(range, size) else {
            read.commit().await.map_err(RasterHttpError::Domain)?;
            return Err(RasterHttpError::RangeNotSatisfiable(
                Some(size),
                response_headers,
            ));
        };
        let data = raster::file_slice(&mut read, layer_id, start + 1, end - start + 1)
            .await
            .map_err(RasterHttpError::Domain)?
            .ok_or(RasterHttpError::NotFound("Raster layer not found"))?;
        read.commit().await.map_err(RasterHttpError::Domain)?;
        response_headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).map_err(|_| {
                RasterHttpError::Domain(AppError::internal("invalid content range"))
            })?,
        );
        response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/tiff"));
        let mut response = Response::new(Body::from(data));
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        *response.headers_mut() = response_headers;
        return Ok(response);
    }

    let data = raster::file(&mut read, layer_id)
        .await
        .map_err(RasterHttpError::Domain)?;
    read.commit().await.map_err(RasterHttpError::Domain)?;
    let Some(data) = data else {
        return Err(RasterHttpError::NotFound("Raster layer not found"));
    };
    response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/tiff"));
    let mut response = Response::new(Body::from(data));
    *response.headers_mut() = response_headers;
    Ok(response)
}

/// The first `max` bytes of a satisfiable range: a COG reader asks for headers and tiles,
/// and a shorter `206` with its exact `Content-Range` stays within one bounded read.
fn capped_range((start, end): (i64, i64), max: i64) -> (i64, i64) {
    (start, end.min(start + max - 1))
}

/// A whole-file read of a cloud-backed layer is not a capability (SPEC 103 FR-005).
pub(crate) fn range_only() -> AppError {
    AppError::conflict(
        "RASTER_SOURCE_RANGE_ONLY",
        "This raster is stored in Cloud and is read only in byte ranges; whole-file download is not supported.",
    )
}

/// A cloud-backed layer (ADR-010) is read only in bounded ranges of its pinned version;
/// the whole object is never streamed or loaded.
async fn cloud_range(
    organization_id: Uuid,
    project_id: Uuid,
    (object_key, bytes, etag): (String, i64, String),
    range: Option<&HeaderValue>,
    mut response_headers: HeaderMap,
) -> Result<Response, RasterHttpError> {
    use crate::transfers::object_s3::{CommittedObjectReader, TenantKey, MAX_RANGE_BYTES};
    if range.is_none() {
        return Err(RasterHttpError::Domain(range_only()));
    }
    let Some((start, end)) = range
        .and_then(|value| value.to_str().ok())
        .and_then(|value| parse_raster_byte_range(value, bytes))
        .map(|range| capped_range(range, i64::from(MAX_RANGE_BYTES)))
    else {
        return Err(RasterHttpError::RangeNotSatisfiable(
            Some(bytes),
            response_headers,
        ));
    };
    let read = async {
        let key = TenantKey::stored(organization_id, project_id, &object_key)?;
        let reader = CommittedObjectReader::open(
            crate::transfers::object_client()?,
            key,
            u64::try_from(bytes).map_err(|_| TransferError::internal("invalid object size"))?,
            &etag,
        )
        .await?;
        reader
            .read(
                u64::try_from(start).map_err(|_| TransferError::internal("invalid range"))?,
                u32::try_from(end - start + 1)
                    .map_err(|_| TransferError::internal("invalid range"))?,
            )
            .await
    };
    let data = read.await.map_err(RasterHttpError::Storage)?;
    response_headers.insert(
        header::CONTENT_RANGE,
        HeaderValue::from_str(&format!("bytes {start}-{end}/{bytes}"))
            .map_err(|_| RasterHttpError::Domain(AppError::internal("invalid content range")))?,
    );
    response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/tiff"));
    let mut response = Response::new(Body::from(data));
    *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    *response.headers_mut() = response_headers;
    Ok(response)
}

async fn delete_raster_layer(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path((organization_id, project_id, layer_id)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, RasterHttpError> {
    csrf_as(&state, &auth, &headers).map_err(RasterHttpError::Access)?;
    let mut edit = read_as(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::UnrestrictedEdit,
    )
    .await
    .map_err(RasterHttpError::Access)?;
    let actor_id = edit.actor_id();
    // Being cloud-backed never changes, unlike the pin, which a publication still storing its
    // archive may set concurrently: decide by the source so no archive outlives its layer.
    let cloud = raster::cloud_source(&mut edit, layer_id)
        .await
        .map_err(RasterHttpError::Domain)?;
    let deleted = raster::delete_layer(&mut edit, actor_id, auth.display_name(), layer_id)
        .await
        .map_err(RasterHttpError::Domain)?;
    if deleted.is_none() {
        edit.commit().await.map_err(RasterHttpError::Domain)?;
        return Err(RasterHttpError::NotFound("Raster layer not found"));
    }
    edit.commit().await.map_err(RasterHttpError::Domain)?;
    // The layer's derived archive goes with it (absent is fine); the cloud original is kept.
    if cloud.is_some() {
        let removed = async {
            let key = derived_key((organization_id, project_id), layer_id)?;
            crate::transfers::object_client()?.delete_object(&key).await
        };
        if removed.await.is_err() {
            tracing::warn!(layer = %layer_id, "derived WebP archive of a deleted layer was not removed");
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

enum RasterHttpError {
    Access(CatalogError),
    Domain(AppError),
    NotFound(&'static str),
    RangeNotSatisfiable(Option<i64>, HeaderMap),
    Storage(TransferError),
}

impl IntoResponse for RasterHttpError {
    fn into_response(self) -> Response {
        match self {
            Self::Access(error) => error.into_response(),
            Self::NotFound(detail) => (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"detail": detail})),
            )
                .into_response(),
            Self::RangeNotSatisfiable(size, mut headers) => {
                if let Some(size) = size {
                    if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
                        headers.insert(header::CONTENT_RANGE, value);
                    }
                }
                let mut response = Response::new(Body::empty());
                *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
                *response.headers_mut() = headers;
                response
            }
            Self::Storage(error) => crate::transfers::transfer_error_response(error),
            Self::Domain(AppError::Internal { internal_detail }) => {
                tracing::error!(detail = %internal_detail, "raster request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
            }
            Self::Domain(error) => {
                let status = StatusCode::from_u16(error.status_code())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                (status, Json(error.to_envelope(None))).into_response()
            }
        }
    }
}

pub const ANALYZE_UPLOAD_LIMIT: u64 = 32 * 1024 * 1024;
pub const PERSIST_UPLOAD_LIMIT: u64 = 64 * 1024 * 1024;
pub const PROJECT_RASTER_LIMIT: u64 = 512 * 1024 * 1024;
pub const PROJECT_LAYER_LIMIT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterMethod {
    Band,
    Ndvi,
    Ndwi,
    Ndbi,
    Hillshade,
    Calculator,
    Rgb,
    Clip,
    Change,
    Slope,
    Aspect,
    Mosaic,
    Resample,
    Curvature,
    Reproject,
    Viewshed,
    FlowDirection,
    FlowAccumulation,
    Watershed,
    CutFill,
    Interpolate,
    Rasterize,
    Reclassify,
}

#[derive(Debug, Clone, Copy)]
pub struct StoreIntent<'a> {
    pub method: RasterMethod,
    pub name: &'a str,
    pub primary_file: bool,
    pub primary_id: bool,
    pub second_file: bool,
    pub second_id: bool,
    pub third_file: bool,
    pub third_id: bool,
    pub formula: bool,
    pub clip_geojson: bool,
    /// JSON object of method parameters (target CRS, sun, observer, points, ...).
    pub params: bool,
    pub factor: Option<f64>,
    pub resampling: bool,
    pub sentinel_scene: bool,
    pub sentinel_baseline: bool,
    pub band_a: u8,
    pub band_b: u8,
}

fn invalid(message: &'static str) -> AppError {
    AppError::validation("INVALID_RASTER_REQUEST", message)
}

pub fn validate_store_intent(intent: StoreIntent<'_>) -> Result<(), AppError> {
    if intent.name.trim().is_empty() || intent.name.chars().count() > 160 {
        return Err(invalid("Raster name is required"));
    }
    // Interpolate and rasterize build a new grid from points or features in `params`.
    let sourceless = matches!(
        intent.method,
        RasterMethod::Interpolate | RasterMethod::Rasterize
    );
    if sourceless {
        if intent.primary_file || intent.primary_id {
            return Err(invalid("This operation builds a raster from vector input"));
        }
    } else if intent.primary_file == intent.primary_id {
        return Err(invalid("Provide exactly one source file or project raster"));
    }
    if (intent.second_file && intent.second_id) || (intent.third_file && intent.third_id) {
        return Err(invalid("Choose one source per input"));
    }

    let has_second = intent.second_file || intent.second_id;
    let has_third = intent.third_file || intent.third_id;
    if has_second
        && !matches!(
            intent.method,
            RasterMethod::Ndvi
                | RasterMethod::Ndwi
                | RasterMethod::Ndbi
                | RasterMethod::Calculator
                | RasterMethod::Rgb
                | RasterMethod::Change
                | RasterMethod::Mosaic
                | RasterMethod::CutFill
        )
    {
        return Err(invalid("Second raster is not used by this operation"));
    }
    // The worker validates parameter values; here only their presence per method.
    let params_required = matches!(
        intent.method,
        RasterMethod::Reproject
            | RasterMethod::Viewshed
            | RasterMethod::Interpolate
            | RasterMethod::Rasterize
            | RasterMethod::Reclassify
    ) || (intent.method == RasterMethod::CutFill && !has_second);
    let params_allowed = params_required
        || matches!(
            intent.method,
            RasterMethod::Hillshade | RasterMethod::Watershed | RasterMethod::CutFill
        );
    if (params_required && !intent.params) || (intent.params && !params_allowed) {
        return Err(invalid(
            "Parameters are required only for operations that use them",
        ));
    }
    if has_third && intent.method != RasterMethod::Rgb {
        return Err(invalid("Third raster is only for RGB"));
    }
    if intent.formula != (intent.method == RasterMethod::Calculator)
        || intent.clip_geojson != (intent.method == RasterMethod::Clip)
    {
        return Err(invalid(
            "Formula or clip geometry is required only for its corresponding operation",
        ));
    }
    if intent.method == RasterMethod::Mosaic && !has_second {
        return Err(invalid("Mosaic requires a second raster"));
    }

    let has_factor = intent.factor.is_some();
    if has_factor != (intent.method == RasterMethod::Resample)
        || intent.resampling != (intent.method == RasterMethod::Resample)
    {
        return Err(invalid(
            "Resampling factor and method are required only for resample",
        ));
    }
    if let Some(factor) = intent.factor {
        if !factor.is_finite() || !(0.1..=10.0).contains(&factor) {
            return Err(invalid("Invalid resampling factor"));
        }
    }

    if intent.sentinel_scene != intent.sentinel_baseline {
        return Err(invalid(
            "Sentinel scene and processing baseline are required",
        ));
    }
    if intent.sentinel_scene
        && (!matches!(
            intent.method,
            RasterMethod::Ndvi | RasterMethod::Ndwi | RasterMethod::Ndbi
        ) || !intent.primary_file
            || has_second
            || intent.band_a != 1
            || intent.band_b != 2)
    {
        return Err(invalid(
            "Sentinel analysis uses a three-band spectral crop A/B/SCL",
        ));
    }
    if !(1..=16).contains(&intent.band_a) || !(1..=16).contains(&intent.band_b) {
        return Err(invalid("Raster band must be between 1 and 16"));
    }
    Ok(())
}

pub fn valid_geotiff_magic(magic: [u8; 4]) -> bool {
    matches!(
        magic,
        [b'I', b'I', b'*', 0]
            | [b'M', b'M', 0, b'*']
            | [b'I', b'I', b'+', 0]
            | [b'M', b'M', 0, b'+']
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_ranges_are_capped_to_one_bounded_read() {
        let mib = 1024 * 1024;
        let size = 10 * mib;
        let capped = |header: &str| {
            parse_raster_byte_range(header, size).map(|range| capped_range(range, mib))
        };
        assert_eq!(capped("bytes=0-1023"), Some((0, 1023)));
        // An open or oversized range answers its first MiB with an exact Content-Range.
        assert_eq!(capped("bytes=0-"), Some((0, mib - 1)));
        assert_eq!(capped("bytes=100-"), Some((100, 100 + mib - 1)));
        assert_eq!(capped("bytes=-16384"), Some((size - 16384, size - 1)));
        assert_eq!(
            capped(&format!("bytes={}-", size - 10)),
            Some((size - 10, size - 1))
        );
        // Unsatisfiable or multi-range requests are refused (416), never a whole object.
        assert_eq!(capped(&format!("bytes={size}-")), None);
        assert_eq!(capped("bytes=0-1,4-5"), None);
        assert_eq!(capped("items=0-1"), None);
    }

    #[tokio::test]
    async fn whole_cloud_file_reads_are_a_typed_refusal() {
        let pinned = ("unused".to_owned(), 10, "\"v1\"".to_owned());
        let refused = cloud_range(Uuid::nil(), Uuid::nil(), pinned, None, HeaderMap::new()).await;
        let Err(RasterHttpError::Domain(error)) = refused else {
            panic!("a whole-file read of a cloud-backed raster must be refused before any provider read");
        };
        assert_eq!(error.status_code(), 409);
        assert_eq!(error.code(), "RASTER_SOURCE_RANGE_ONLY");
    }

    fn base(method: RasterMethod) -> StoreIntent<'static> {
        StoreIntent {
            method,
            name: "Raster",
            primary_file: true,
            primary_id: false,
            second_file: false,
            second_id: false,
            third_file: false,
            third_id: false,
            formula: false,
            clip_geojson: false,
            params: false,
            factor: None,
            resampling: false,
            sentinel_scene: false,
            sentinel_baseline: false,
            band_a: 1,
            band_b: 2,
        }
    }

    #[test]
    fn byte_range_parser_matches_python_contract() {
        assert_eq!(parse_raster_byte_range("bytes=0-3", 10), Some((0, 3)));
        assert_eq!(parse_raster_byte_range("bytes=4-", 10), Some((4, 9)));
        assert_eq!(parse_raster_byte_range("bytes=-4", 10), Some((6, 9)));
        assert_eq!(parse_raster_byte_range("bytes=0-999", 10), Some((0, 9)));
        assert_eq!(parse_raster_byte_range("bytes=-99", 10), Some((0, 9)));
        assert_eq!(parse_raster_byte_range("bytes=10-11", 10), None);
        assert_eq!(parse_raster_byte_range("bytes=-0", 10), None);
        assert_eq!(parse_raster_byte_range("bytes=abc-def", 10), None);
        assert_eq!(parse_raster_byte_range("bytes=1-2,4-5", 10), None);
    }

    #[test]
    fn request_policy_matches_python_cross_field_guards() {
        assert!(validate_store_intent(base(RasterMethod::Band)).is_ok());

        let mut mosaic = base(RasterMethod::Mosaic);
        assert!(validate_store_intent(mosaic).is_err());
        mosaic.second_file = true;
        assert!(validate_store_intent(mosaic).is_ok());

        let mut calc = base(RasterMethod::Calculator);
        assert!(validate_store_intent(calc).is_err());
        calc.formula = true;
        assert!(validate_store_intent(calc).is_ok());

        let mut resample = base(RasterMethod::Resample);
        resample.factor = Some(2.0);
        resample.resampling = true;
        assert!(validate_store_intent(resample).is_ok());

        let mut sentinel = base(RasterMethod::Ndvi);
        sentinel.sentinel_scene = true;
        sentinel.sentinel_baseline = true;
        assert!(validate_store_intent(sentinel).is_ok());
        sentinel.second_id = true;
        assert!(validate_store_intent(sentinel).is_err());
    }

    #[test]
    fn terrain_and_vector_methods_need_their_inputs() {
        let mut reproject = base(RasterMethod::Reproject);
        assert!(validate_store_intent(reproject).is_err());
        reproject.params = true;
        assert!(validate_store_intent(reproject).is_ok());

        let mut slope = base(RasterMethod::Slope);
        slope.params = true;
        assert!(validate_store_intent(slope).is_err());
        let mut shade = base(RasterMethod::Hillshade);
        assert!(validate_store_intent(shade).is_ok());
        shade.params = true;
        assert!(validate_store_intent(shade).is_ok());

        // Cut/fill: a level in params, or a second DEM.
        let mut cut = base(RasterMethod::CutFill);
        assert!(validate_store_intent(cut).is_err());
        cut.second_id = true;
        assert!(validate_store_intent(cut).is_ok());
        cut.second_id = false;
        cut.params = true;
        assert!(validate_store_intent(cut).is_ok());

        let mut viewshed = base(RasterMethod::Viewshed);
        viewshed.second_file = true;
        viewshed.params = true;
        assert!(validate_store_intent(viewshed).is_err());

        // Interpolate and rasterize take no source raster.
        for method in [RasterMethod::Interpolate, RasterMethod::Rasterize] {
            let mut intent = base(method);
            intent.params = true;
            assert!(validate_store_intent(intent).is_err());
            intent.primary_file = false;
            assert!(validate_store_intent(intent).is_ok());
            intent.params = false;
            assert!(validate_store_intent(intent).is_err());
        }
        let mut band = base(RasterMethod::Band);
        band.primary_file = false;
        assert!(validate_store_intent(band).is_err());
    }

    #[test]
    fn geotiff_magic_is_fail_closed() {
        assert!(valid_geotiff_magic(*b"II*\0"));
        assert!(valid_geotiff_magic(*b"MM\0*"));
        assert!(valid_geotiff_magic(*b"II+\0"));
        assert!(valid_geotiff_magic(*b"MM\0+"));
        assert!(!valid_geotiff_magic(*b"PK\x03\x04"));
    }

    /// SPEC 103 FR-006: a WebP tile is two `If-Match` ranges of the pinned archive (header and
    /// root, then exactly the tile); absent tiles are `None`, a damaged archive is refused.
    #[tokio::test]
    async fn webp_tiles_are_pinned_ranges_of_the_derived_archive() {
        use crate::transfers::object_s3::tests::fixture_bytes;
        let set = ovg_pmtiles::Tileset {
            tile_type: ovg_pmtiles::WEBP,
            min_zoom: 0,
            max_zoom: 1,
            bounds: [105.0, 20.0, 106.0, 21.0],
            metadata: r#"{"attribution":"OpenVietGIS"}"#,
        };
        let tile = |z, x, y| ovg_pmtiles::tile_id(z, x, y).unwrap();
        let archive = ovg_pmtiles::write(
            &set,
            vec![
                (tile(0, 0, 0), b"RIFF-zero".to_vec()),
                (tile(1, 1, 0), b"RIFF-one".to_vec()),
            ],
        )
        .unwrap();
        let size = archive.len();
        let header = ovg_pmtiles::Header::decode(&archive, size as u64).unwrap();
        let at = archive.windows(8).position(|w| w == b"RIFF-one").unwrap();
        assert_eq!(header.tiles.0 as usize + 9, at);
        let etag = "\"d-1\"".to_owned();
        let range = |start: usize, end: usize| {
            Some((
                206,
                vec![
                    ("etag", etag.clone()),
                    ("content-range", format!("bytes {start}-{}/{size}", end - 1)),
                ],
                archive[start..end].to_vec(),
            ))
        };
        let ids = (Uuid::from_u128(1), Uuid::from_u128(2));
        let layer = Uuid::from_u128(3);
        let pin = (size as i64, etag.clone());

        let (client, seen) = fixture_bytes(vec![range(0, size), range(at, at + 8)]).await;
        let found = webp_tile(&client, ids, layer, pin.clone(), (1, 1, 0))
            .await
            .unwrap();
        assert_eq!(found.as_deref(), Some(&b"RIFF-one"[..]));
        let seen = seen.lock().unwrap().clone();
        let key = derived_key(ids, layer).unwrap();
        assert!(seen[0].target.ends_with(key.as_str()));
        assert_eq!(
            seen[0].header("range"),
            Some(format!("bytes=0-{}", size - 1).as_str())
        );
        assert_eq!(
            seen[1].header("range"),
            Some(format!("bytes={at}-{}", at + 7).as_str())
        );
        assert!(seen
            .iter()
            .all(|s| s.header("if-match") == Some(etag.as_str())));

        // A tile the archive does not hold reads only the directory.
        let (client, seen) = fixture_bytes(vec![range(0, size)]).await;
        let missing = webp_tile(&client, ids, layer, pin.clone(), (1, 0, 1))
            .await
            .unwrap();
        assert_eq!((missing, seen.lock().unwrap().len()), (None, 1));

        // A damaged directory is refused, never served.
        let mut damaged = archive.clone();
        damaged[header.root.0 as usize + 12] ^= 0xff;
        let answer = Some((
            206,
            vec![
                ("etag", etag.clone()),
                ("content-range", format!("bytes 0-{}/{size}", size - 1)),
            ],
            damaged,
        ));
        let (client, _) = fixture_bytes(vec![answer]).await;
        assert!(webp_tile(&client, ids, layer, pin, (0, 0, 0))
            .await
            .is_err());
    }
}
