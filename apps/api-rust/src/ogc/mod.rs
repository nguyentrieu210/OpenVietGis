//! SPEC 090 OGC publishing: OGC API Features, WFS 2.0 and WMS 1.3.0 over the layers a project
//! publishes. Every request authenticates and authorizes through the canonical `read_as`
//! path (`ProjectReadPolicy::Unrestricted`), the same project grants, credential ceiling,
//! tenant pinning and RLS as the REST API; GIS-scoped accounts are refused there. Tokens the
//! OGC page issues are OGC-only (empty ceiling): only this module accepts them, so they never
//! reach the REST API and its unpublished layers.

mod features;
mod wfs;
mod wms;

use axum::extract::{FromRequestParts, Path, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use ovg_core::AppError;
use ovg_storage::catalog::{FeatureRequest, FeatureWindow, ProjectRead, ProjectReadPolicy};
use ovg_storage::editing::authenticate_ogc_service;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::catalog::{project_read, read_as, CatalogError, ReadActor};
use crate::identity::{require_csrf, HumanSession, IdentityError};
use crate::AppState;

const BASE: &str = "/organizations/{organization_id}/projects/{project_id}/ogc";
/// URL parameter for desktop GIS clients that cannot set a header; a bearer header wins.
const TOKEN_PARAM: &str = "access_token";
pub(crate) const CRS84: &str = "http://www.opengis.net/def/crs/OGC/1.3/CRS84";
pub(crate) const MAX_PAGE: usize = 1000;
pub(crate) const MAX_OFFSET: i64 = 1_000_000;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/publications"), get(list_publications))
        .route(
            &format!("{BASE}/publications/{{layer_id}}"),
            put(set_publication),
        )
        .route(&format!("{BASE}/features"), get(features::landing))
        .route(
            &format!("{BASE}/features/conformance"),
            get(features::conformance),
        )
        .route(&format!("{BASE}/features/api"), get(features::api))
        .route(
            &format!("{BASE}/features/collections"),
            get(features::collections),
        )
        .route(
            &format!("{BASE}/features/collections/{{collection_id}}"),
            get(features::collection),
        )
        .route(
            &format!("{BASE}/features/collections/{{collection_id}}/items"),
            get(features::items),
        )
        .route(
            &format!("{BASE}/features/collections/{{collection_id}}/items/{{feature_id}}"),
            get(features::item),
        )
        .route(&format!("{BASE}/wfs"), get(wfs::service))
        .route(&format!("{BASE}/wms"), get(wms::service))
}

// ----- Request context and authorization -----

/// Decoded query parameters, in request order.
pub(crate) struct Params(Vec<(String, String)>);

impl Params {
    fn parse(query: Option<&str>) -> Self {
        Self(
            url::form_urlencoded::parse(query.unwrap_or_default().as_bytes())
                .into_owned()
                .collect(),
        )
    }

    /// Exact-name lookup (OGC API parameters are case sensitive).
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Case-insensitive lookup (WMS/WFS key-value parameters).
    pub(crate) fn kvp(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// One authorized service request: the open read scope and how to build absolute links.
pub(crate) struct Service<'a> {
    pub(crate) read: ProjectRead<'a>,
    pub(crate) params: Params,
    /// Absolute `.../ogc` URL, from configuration (never request headers).
    pub(crate) base: String,
    /// A token that arrived in the URL is repeated in generated links so clients that follow
    /// them stay authenticated; a header token is never written into a response.
    token: Option<String>,
}

impl Service<'_> {
    /// `{base}{path}?{query}` with the URL token appended when the request carried one.
    pub(crate) fn link(&self, path: &str, query: &[(&str, String)]) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in query {
            serializer.append_pair(key, value);
        }
        if let Some(token) = &self.token {
            serializer.append_pair(TOKEN_PARAM, token);
        }
        let query = serializer.finish();
        if query.is_empty() {
            format!("{}{path}", self.base)
        } else {
            format!("{}{path}?{query}", self.base)
        }
    }

    /// The published, ready layers (one when `only` is set), in a stable order.
    pub(crate) async fn layers(&mut self, only: Option<Uuid>) -> Result<Vec<Layer>, Fail> {
        let ids = ovg_storage::ogc::published_layer_ids(&mut self.read)
            .await
            .map_err(Fail::Domain)?;
        let mut layers = Vec::new();
        for id in ids.into_iter().filter(|id| only.is_none_or(|o| o == *id)) {
            let wire = self.read.get_layer(id).await.map_err(Fail::Domain)?;
            if let Some(layer) = Layer::from_wire(&wire) {
                layers.push(layer);
            }
        }
        Ok(layers)
    }

    pub(crate) async fn layer(&mut self, id: Uuid) -> Result<Layer, Fail> {
        self.layers(Some(id))
            .await?
            .pop()
            .ok_or_else(|| Fail::NotFound("collection not found".into()))
    }

    /// Features of `layer` in `crs`, windowed; returns the items (at most `limit + 1`).
    pub(crate) async fn features(
        &mut self,
        layer: &Layer,
        crs: u32,
        window: &FeatureWindow,
    ) -> Result<Vec<Value>, Fail> {
        let request = layer.request(crs);
        let page = self
            .read
            .feature_window(&request, window)
            .await
            .map_err(Fail::Domain)?;
        Ok(items(page))
    }

    pub(crate) async fn feature(
        &mut self,
        layer: &Layer,
        crs: u32,
        feature_id: &str,
    ) -> Result<Value, Fail> {
        let request = layer.request(crs);
        let mut detail = self
            .read
            .feature_detail(&request, feature_id)
            .await
            .map_err(Fail::Domain)?;
        let mut feature = detail["feature"].take();
        strip_reference(&mut feature);
        Ok(feature)
    }

    /// A KVP service endpoint ending in `?` or `&`, as OWS DCP links must.
    pub(crate) fn endpoint(&self, path: &str) -> String {
        let link = self.link(path, &[]);
        let separator = if link.contains('?') { '&' } else { '?' };
        format!("{link}{separator}")
    }

    pub(crate) async fn finish(self) -> Result<(), Fail> {
        self.read.commit().await.map_err(Fail::Domain)
    }
}

fn items(mut page: Value) -> Vec<Value> {
    let mut items = match page["items"].take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    items.iter_mut().for_each(strip_reference);
    items
}

fn strip_reference(item: &mut Value) {
    if let Some(geometry) = item.get_mut("geometry").and_then(Value::as_object_mut) {
        geometry.remove("coordinate_reference");
    }
}

/// Authenticate (header bearer, then `access_token`, then the browser session) and open the
/// canonical read scope. Failures render exactly as the REST API's.
pub(crate) async fn open(
    state: &AppState,
    organization_id: Uuid,
    project_id: Uuid,
    request: Request,
) -> Result<Service<'_>, Fail> {
    let (mut parts, _) = request.into_parts();
    let params = Params::parse(parts.uri.query());
    let actor = ogc_actor(state, &mut parts, &params).await?;
    let token = match &actor {
        ReadActor::Bearer(raw) if !has_bearer(&parts) => Some(raw.clone()),
        _ => None,
    };
    let read = match &actor {
        ReadActor::Bearer(raw) => service_read(state, raw, organization_id, project_id).await,
        ReadActor::Human(_) => {
            read_as(
                state,
                &actor,
                organization_id,
                project_id,
                ProjectReadPolicy::Unrestricted,
            )
            .await
        }
    }
    .map_err(Fail::Access)?;
    let base = format!(
        "{}/api/v1/organizations/{organization_id}/projects/{project_id}/ogc",
        state.config.api_public_base_url.trim_end_matches('/')
    );
    Ok(Service {
        read,
        params,
        base,
        token,
    })
}

/// The OGC entry point for machine principals (SPEC 090): a service credential from a bearer
/// header, else from `access_token`, else the browser session. A bearer header always wins;
/// another scheme (Basic from a proxy or a QGIS auth config) does not hide the URL token.
async fn ogc_actor(
    state: &AppState,
    parts: &mut Parts,
    params: &Params,
) -> Result<ReadActor, Fail> {
    let token = params
        .get(TOKEN_PARAM)
        .map(str::trim)
        .filter(|t| !t.is_empty());
    if let (false, Some(token)) = (has_bearer(parts), token) {
        return Ok(ReadActor::Bearer(token.to_owned()));
    }
    ReadActor::from_request_parts(parts, state)
        .await
        .map_err(|error| Fail::Identity(Box::new(error)))
}

/// `Authorization: Bearer ...`, matched as `ReadActor` matches it.
fn has_bearer(parts: &Parts) -> bool {
    parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.get(..7))
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
}

/// The service-credential read: like `read_as`, but it also accepts an OGC-only credential,
/// which every other route refuses. Its scope is the published layers `Service` serves.
async fn service_read<'a>(
    state: &'a AppState,
    raw: &str,
    organization_id: Uuid,
    project_id: Uuid,
) -> Result<ProjectRead<'a>, CatalogError> {
    let pool = state.db_pool.as_ref().ok_or_else(|| {
        AppError::service_unavailable("DATABASE_UNAVAILABLE", "database unavailable")
    })?;
    let service = authenticate_ogc_service(pool, organization_id, raw)
        .await
        .map_err(crate::catalog_write::edit_to_catalog_error)?;
    ProjectRead::begin_service(
        pool,
        organization_id,
        project_id,
        &service,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .map_err(CatalogError::spatial)
}

// ----- Published layers -----

pub(crate) struct Layer {
    pub(crate) id: Uuid,
    pub(crate) title: String,
    pub(crate) native: u32,
    /// `Point`, `LineString` or `Polygon`.
    pub(crate) family: String,
    /// `(field_id, display name, type)` in schema order.
    pub(crate) fields: Vec<(String, String, String)>,
    content_revision: String,
    schema_revision: String,
    /// Native-CRS extent.
    extent: Option<[f64; 4]>,
}

impl Layer {
    fn from_wire(wire: &Value) -> Option<Self> {
        let source = &wire["source"];
        let family = source["schema"]["geometry_family"].as_str()?;
        if source["validation_state"] != "ready"
            || !matches!(family, "Point" | "LineString" | "Polygon")
        {
            return None;
        }
        let fields: Vec<(String, String, String)> = source["schema"]["fields"]
            .as_array()?
            .iter()
            .filter_map(|f| {
                Some((
                    f["field_id"].as_str()?.to_owned(),
                    f["name"].as_str()?.to_owned(),
                    f["type"].as_str()?.to_owned(),
                ))
            })
            .collect();
        // Field ids become XML element names: refuse anything outside the schema pattern.
        if !fields.iter().all(|(id, _, _)| is_field_id(id)) {
            return None;
        }
        let extent = &source["extent"];
        let extent = ["min_x", "min_y", "max_x", "max_y"]
            .map(|key| extent[key].as_f64())
            .iter()
            .copied()
            .collect::<Option<Vec<f64>>>()
            .map(|v| [v[0], v[1], v[2], v[3]]);
        Some(Self {
            id: Uuid::parse_str(wire["id"].as_str()?).ok()?,
            title: wire["name"].as_str()?.to_owned(),
            native: u32::try_from(source["stored_crs"]["code"].as_u64()?).ok()?,
            family: family.to_owned(),
            fields,
            content_revision: source["content_revision"].as_str()?.to_owned(),
            schema_revision: source["schema_revision"].as_str()?.to_owned(),
            extent,
        })
    }

    fn request(&self, crs: u32) -> FeatureRequest<'_> {
        FeatureRequest {
            layer_id: self.id,
            content_revision: &self.content_revision,
            schema_revision: &self.schema_revision,
            include_geometry: true,
            response_crs: Some(crs),
        }
    }

    /// WMS/WFS name: an NCName that never collides with user text.
    pub(crate) fn name(&self) -> String {
        format!("layer_{}", self.id.simple())
    }

    /// Parse a `layer_<32 hex>` name, with or without a namespace prefix.
    pub(crate) fn parse_name(name: &str) -> Option<Uuid> {
        let local = name.rsplit(':').next()?.trim();
        let hex = local.strip_prefix("layer_")?;
        (hex.len() == 32)
            .then(|| Uuid::try_parse(hex).ok())
            .flatten()
    }

    /// Lon/lat bounds for capabilities: exact for a geographic native CRS, else the CRS's
    /// area of use. shortcut: projected extents are not reprojected; upgrade with display_extent.
    pub(crate) fn wgs84_bounds(&self) -> [f64; 4] {
        match (self.native, self.extent) {
            (4326 | 4756, Some(extent)) => extent,
            (code, _) if ovg_core::crs::is_native_vn2000(code) => [102.14, 8.33, 109.47, 23.4],
            _ => [-180.0, -90.0, 180.0, 90.0],
        }
    }
}

/// `^[A-Za-z][A-Za-z0-9_]{0,63}$`, the catalog's field id pattern.
pub(crate) fn is_field_id(id: &str) -> bool {
    id.len() <= 64
        && id.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// ----- CRS -----

/// A requested CRS: `Crs84` is lon/lat; an EPSG geographic code follows EPSG axis order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Crs {
    Crs84,
    Epsg(u32),
}

impl Crs {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if matches!(
            value,
            "CRS:84" | "OGC:CRS84" | "urn:ogc:def:crs:OGC:1.3:CRS84" | "urn:ogc:def:crs:OGC::CRS84"
        ) || value.ends_with("//www.opengis.net/def/crs/OGC/1.3/CRS84")
        {
            return Some(Self::Crs84);
        }
        let code = if let Some(code) = value.strip_prefix("EPSG:") {
            code
        } else if let Some(rest) = value.strip_prefix("urn:ogc:def:crs:EPSG:") {
            rest.rsplit(':').next()?
        } else {
            value
                .split_once("//www.opengis.net/def/crs/EPSG/")?
                .1
                .rsplit('/')
                .next()?
        };
        code.parse::<u32>()
            .ok()
            .filter(|code| (1..=999_999).contains(code))
            .map(Self::Epsg)
    }

    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Crs84 => 4326,
            Self::Epsg(code) => code,
        }
    }

    /// EPSG geographic CRSs are latitude first.
    pub(crate) fn lat_first(self) -> bool {
        matches!(self, Self::Epsg(4326 | 4756))
    }

    pub(crate) fn uri(self) -> String {
        match self {
            Self::Crs84 => CRS84.to_owned(),
            Self::Epsg(code) => format!("http://www.opengis.net/def/crs/EPSG/0/{code}"),
        }
    }

    /// Whether `layer` can be served in this CRS (WGS 84 or its own native CRS).
    pub(crate) fn serves(self, layer: &Layer) -> bool {
        self.code() == 4326 || self.code() == layer.native
    }
}

/// The lower-cased REQUEST of a KVP (WMS/WFS) call, after the SERVICE and VERSION checks.
pub(crate) fn kvp_request(
    params: &Params,
    service: &str,
    versions: &[&str],
) -> Result<String, Fail> {
    if params
        .kvp("SERVICE")
        .is_some_and(|value| !value.trim().eq_ignore_ascii_case(service))
    {
        return Err(Fail::Bad(
            "InvalidParameterValue",
            format!("SERVICE must be {service}"),
        ));
    }
    let request = params
        .kvp("REQUEST")
        .ok_or_else(|| Fail::Bad("MissingParameterValue", "REQUEST is required".into()))?
        .trim()
        .to_ascii_lowercase();
    if request == "getcapabilities" {
        if let Some(accepted) = params.kvp("ACCEPTVERSIONS") {
            if !accepted.split(',').any(|v| versions.contains(&v.trim())) {
                return Err(Fail::Bad(
                    "VersionNegotiationFailed",
                    format!("supported versions: {}", versions.join(", ")),
                ));
            }
        }
    } else if params
        .kvp("VERSION")
        .is_some_and(|value| !versions.contains(&value.trim()))
    {
        return Err(Fail::Bad(
            "InvalidParameterValue",
            format!("supported versions: {}", versions.join(", ")),
        ));
    }
    Ok(request)
}

/// Swap every coordinate pair of a GeoJSON geometry (x/y to the CRS axis order).
pub(crate) fn swap_axes(coordinates: &mut Value) {
    if let Some(items) = coordinates.as_array_mut() {
        if items.first().is_some_and(Value::is_number) {
            if items.len() >= 2 {
                items.swap(0, 1);
            }
        } else {
            items.iter_mut().for_each(swap_axes);
        }
    }
}

/// Four comma-separated finite numbers, min before max; an optional trailing CRS.
pub(crate) fn parse_bbox(value: &str) -> Option<([f64; 4], Option<&str>)> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    let (numbers, crs) = match parts.len() {
        4 => (&parts[..], None),
        5 => (&parts[..4], Some(parts[4])),
        _ => return None,
    };
    let mut bbox = [0.0; 4];
    for (slot, text) in bbox.iter_mut().zip(numbers) {
        *slot = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
    }
    (bbox[0] < bbox[2] && bbox[1] < bbox[3]).then_some((bbox, crs))
}

/// A bbox given in `crs` axis order, as x/y in the CRS's code.
pub(crate) fn bbox_xy(bbox: [f64; 4], crs: Crs) -> [f64; 4] {
    if crs.lat_first() {
        [bbox[1], bbox[0], bbox[3], bbox[2]]
    } else {
        bbox
    }
}

/// Window for `layer` read in `output`: the bbox (given in `bbox_crs`) must be in the output
/// CRS or the layer's native CRS, the two the pinned read can filter on.
pub(crate) fn window(
    layer: &Layer,
    output: Crs,
    bbox: Option<([f64; 4], Crs)>,
    offset: i64,
    limit: usize,
) -> Result<FeatureWindow, Fail> {
    let (bbox, bbox_native) = match bbox {
        None => (None, false),
        Some((bbox, crs)) if crs.code() == output.code() => (Some(bbox_xy(bbox, crs)), false),
        Some((bbox, crs)) if crs.code() == layer.native => (Some(bbox_xy(bbox, crs)), true),
        Some(_) => {
            return Err(Fail::Bad(
                "InvalidParameterValue",
                "bbox CRS must be the output CRS or the layer's native CRS".into(),
            ))
        }
    };
    Ok(FeatureWindow {
        bbox,
        bbox_native,
        offset,
        limit,
    })
}

/// The offset of a next-page link, when more rows exist and a client may request it: an
/// offset past `MAX_OFFSET` would be refused, so no link points there.
pub(crate) fn next_offset(more: bool, offset: i64, limit: usize) -> Option<i64> {
    let next = offset + limit as i64;
    (more && next <= MAX_OFFSET).then_some(next)
}

// ----- XML -----

/// XML 1.0 text/attribute escaping; characters XML 1.0 forbids are dropped.
pub(crate) fn xml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A JSON attribute as XML text (strings verbatim, other scalars in JSON form).
pub(crate) fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(crate) fn respond(
    status: StatusCode,
    content_type: &'static str,
    body: impl Into<axum::body::Body>,
) -> Response {
    let mut response = Response::new(body.into());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    // Tenant data: never stored by shared caches, never sniffed into another type.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

// ----- Errors -----

pub(crate) enum Fail {
    /// Authentication or authorization failed: rendered exactly as the REST API does.
    Access(CatalogError),
    Identity(Box<IdentityError>),
    /// Protocol-level invalid request: (OWS exception code, message).
    Bad(&'static str, String),
    NotFound(String),
    Domain(AppError),
}

impl Fail {
    /// `Some(response)` for access failures; else the protocol status, code and message.
    pub(crate) fn split(self) -> Result<(StatusCode, &'static str, String), Box<Response>> {
        match self {
            Self::Access(error) => Err(Box::new(error.into_response())),
            Self::Identity(error) => Err(Box::new((*error).into_response())),
            Self::Bad(code, message) => Ok((StatusCode::BAD_REQUEST, code, message)),
            Self::NotFound(message) => Ok((StatusCode::NOT_FOUND, "NotFound", message)),
            Self::Domain(AppError::Internal { internal_detail }) => {
                tracing::error!(detail = %internal_detail, "ogc request failed");
                Ok((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "NoApplicableCode",
                    "internal error".into(),
                ))
            }
            Self::Domain(error) => {
                let status = StatusCode::from_u16(error.status_code())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                // Authorization outcomes keep their REST rendering.
                if matches!(status.as_u16(), 401 | 403) {
                    return Err(Box::new(CatalogError::from(error).into_response()));
                }
                let status = if status == StatusCode::UNPROCESSABLE_ENTITY {
                    StatusCode::BAD_REQUEST
                } else {
                    status
                };
                let code = if status.is_client_error() {
                    "InvalidParameterValue"
                } else {
                    "NoApplicableCode"
                };
                Ok((status, code, format!("{}: {error}", error.code())))
            }
        }
    }
}

// ----- Publication management (project managers, human sessions) -----

async fn list_publications(
    State(state): State<AppState>,
    auth: HumanSession,
    Path((organization_id, project_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, CatalogError> {
    let mut read = project_read(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::Unrestricted,
    )
    .await?;
    let ids = ovg_storage::ogc::published_layer_ids(&mut read)
        .await
        .map_err(CatalogError::from)?;
    read.commit().await?;
    Ok(Json(json!({ "layer_ids": ids })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicationBody {
    published: bool,
}

/// Publishing exposes data to outside parties: a person with project.manage decides, never
/// a machine credential.
async fn set_publication(
    State(state): State<AppState>,
    auth: HumanSession,
    headers: HeaderMap,
    Path((organization_id, project_id, layer_id)): Path<(Uuid, Uuid, Uuid)>,
    body: axum::body::Bytes,
) -> Result<StatusCode, CatalogError> {
    require_csrf(&state, &auth, &headers).map_err(CatalogError::Identity)?;
    let body: PublicationBody =
        serde_json::from_slice(&body).map_err(|_| CatalogError::InvalidRequest)?;
    let mut read = project_read(
        &state,
        &auth,
        organization_id,
        project_id,
        ProjectReadPolicy::UnrestrictedManage,
    )
    .await?;
    ovg_storage::ogc::set_published(&mut read, layer_id, body.published, auth.display_name())
        .await
        .map_err(CatalogError::from)?;
    read.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
