//! OGC API - Features Part 1 (Core, GeoJSON) and Part 2 (CRS by reference), read-only.

use axum::extract::{Path, Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{next_offset, open, parse_bbox, respond, swap_axes, Crs, Fail, Layer, Params};
use super::{Service, CRS84, MAX_OFFSET, MAX_PAGE, TOKEN_PARAM};
use crate::AppState;

const JSON: &str = "application/json";
const GEOJSON: &str = "application/geo+json";
const OPENAPI: &str = "application/vnd.oai.openapi+json;version=3.0";
const DEFAULT_LIMIT: usize = 100;

pub(crate) const CONFORMANCE: [&str; 3] = [
    "http://www.opengis.net/spec/ogcapi-features-1/1.0/conf/core",
    "http://www.opengis.net/spec/ogcapi-features-1/1.0/conf/geojson",
    "http://www.opengis.net/spec/ogcapi-features-2/1.0/conf/crs",
];

type ProjectPath = Path<(Uuid, Uuid)>;

fn render(result: Result<Response, Fail>) -> Response {
    match result {
        Ok(response) => response,
        Err(fail) => match fail.split() {
            Err(response) => *response,
            Ok((status, code, description)) => respond(
                status,
                JSON,
                json!({ "code": code, "description": description }).to_string(),
            ),
        },
    }
}

fn ok(content_type: &'static str, body: &Value) -> Response {
    respond(StatusCode::OK, content_type, body.to_string())
}

fn link(svc: &Service<'_>, path: &str, rel: &str, kind: &str, title: &str) -> Value {
    json!({ "href": svc.link(path, &[]), "rel": rel, "type": kind, "title": title })
}

pub(super) async fn landing(
    State(state): State<AppState>,
    Path((org, project)): ProjectPath,
    request: Request,
) -> Response {
    render(
        async {
            let svc = open(&state, org, project, request).await?;
            let body = json!({
                "title": "OpenVietGIS OGC API - Features",
                "description": "Published layers of one OpenVietGIS project.",
                "links": [
                    link(&svc, "/features", "self", JSON, "This document"),
                    link(&svc, "/features/api", "service-desc", OPENAPI, "API definition"),
                    link(&svc, "/features/conformance", "conformance", JSON, "Conformance"),
                    link(&svc, "/features/collections", "data", JSON, "Collections"),
                ],
            });
            svc.finish().await?;
            Ok(ok(JSON, &body))
        }
        .await,
    )
}

pub(super) async fn conformance(
    State(state): State<AppState>,
    Path((org, project)): ProjectPath,
    request: Request,
) -> Response {
    render(
        async {
            open(&state, org, project, request).await?.finish().await?;
            Ok(ok(JSON, &json!({ "conformsTo": CONFORMANCE })))
        }
        .await,
    )
}

pub(super) async fn api(
    State(state): State<AppState>,
    Path((org, project)): ProjectPath,
    request: Request,
) -> Response {
    render(
        async {
            let svc = open(&state, org, project, request).await?;
            let body = openapi(&format!("{}/features", svc.base));
            svc.finish().await?;
            Ok(ok(OPENAPI, &body))
        }
        .await,
    )
}

pub(super) async fn collections(
    State(state): State<AppState>,
    Path((org, project)): ProjectPath,
    request: Request,
) -> Response {
    render(
        async {
            let mut svc = open(&state, org, project, request).await?;
            let layers = svc.layers(None).await?;
            let body = json!({
                "links": [link(&svc, "/features/collections", "self", JSON, "Collections")],
                "collections": layers.iter().map(|l| collection_json(&svc, l)).collect::<Vec<_>>(),
            });
            svc.finish().await?;
            Ok(ok(JSON, &body))
        }
        .await,
    )
}

pub(super) async fn collection(
    State(state): State<AppState>,
    Path((org, project, collection)): Path<(Uuid, Uuid, String)>,
    request: Request,
) -> Response {
    render(
        async {
            let mut svc = open(&state, org, project, request).await?;
            let layer = published(&mut svc, &collection).await?;
            let body = collection_json(&svc, &layer);
            svc.finish().await?;
            Ok(ok(JSON, &body))
        }
        .await,
    )
}

pub(super) async fn items(
    State(state): State<AppState>,
    Path((org, project, collection)): Path<(Uuid, Uuid, String)>,
    request: Request,
) -> Response {
    render(
        async {
            let mut svc = open(&state, org, project, request).await?;
            let layer = published(&mut svc, &collection).await?;
            let query = ItemsQuery::parse(&svc.params, &layer)?;
            let window = super::window(&layer, query.crs, query.bbox, query.offset, query.limit)?;
            let mut rows = svc.features(&layer, query.crs.code(), &window).await?;
            let more = rows.len() > query.limit;
            rows.truncate(query.limit);
            let features: Vec<Value> = rows
                .into_iter()
                .map(|f| feature(f, query.crs.lat_first()))
                .collect();
            let path = format!("/features/collections/{}/items", layer.id);
            let mut links = vec![json!({
                "href": svc.link(&path, &query.echo(query.offset)),
                "rel": "self", "type": GEOJSON, "title": "This page",
            })];
            if let Some(next) = next_offset(more, query.offset, query.limit) {
                links.push(json!({
                    "href": svc.link(&path, &query.echo(next)),
                    "rel": "next", "type": GEOJSON, "title": "Next page",
                }));
            }
            let body = json!({
                "type": "FeatureCollection",
                "timeStamp": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
                "numberReturned": features.len(),
                "features": features,
                "links": links,
            });
            svc.finish().await?;
            Ok(with_crs(ok(GEOJSON, &body), query.crs))
        }
        .await,
    )
}

pub(super) async fn item(
    State(state): State<AppState>,
    Path((org, project, collection, feature_id)): Path<(Uuid, Uuid, String, String)>,
    request: Request,
) -> Response {
    render(
        async {
            let mut svc = open(&state, org, project, request).await?;
            let layer = published(&mut svc, &collection).await?;
            known_only(&svc.params, &["crs"])?;
            let crs = output_crs(&svc.params, &layer)?;
            let valid_id = !feature_id.is_empty()
                && feature_id.len() <= 128
                && feature_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
            if !valid_id {
                return Err(Fail::NotFound("feature not found".into()));
            }
            let row = svc.feature(&layer, crs.code(), &feature_id).await?;
            let mut body = feature(row, crs.lat_first());
            let collection_path = format!("/features/collections/{}", layer.id);
            let crs_query = [("crs", crs.uri())];
            body["links"] = json!([
                {"href": svc.link(&format!("{collection_path}/items/{feature_id}"), &crs_query),
                 "rel": "self", "type": GEOJSON},
                {"href": svc.link(&collection_path, &[]), "rel": "collection", "type": JSON},
            ]);
            svc.finish().await?;
            Ok(with_crs(ok(GEOJSON, &body), crs))
        }
        .await,
    )
}

async fn published(svc: &mut Service<'_>, collection: &str) -> Result<Layer, Fail> {
    let id =
        Uuid::parse_str(collection).map_err(|_| Fail::NotFound("collection not found".into()))?;
    svc.layer(id).await
}

fn with_crs(mut response: Response, crs: Crs) -> Response {
    if let Ok(value) = HeaderValue::from_str(&format!("<{}>", crs.uri())) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("content-crs"), value);
    }
    response
}

/// A catalog feature row as GeoJSON; `swap` puts latitude first (EPSG geographic order).
pub(crate) fn feature(mut row: Value, swap: bool) -> Value {
    let mut geometry = row["geometry"].take();
    if swap {
        swap_axes(&mut geometry["coordinates"]);
    }
    json!({
        "type": "Feature",
        "id": row["feature_id"].take(),
        "geometry": geometry,
        "properties": row["attributes"].take(),
    })
}

/// The CRSs a collection serves: CRS84, EPSG:4326 and the native CRS.
pub(crate) fn crs_list(layer: &Layer) -> Vec<String> {
    let mut list = vec![CRS84.to_owned(), Crs::Epsg(4326).uri()];
    if layer.native != 4326 {
        list.push(Crs::Epsg(layer.native).uri());
    }
    list
}

fn collection_json(svc: &Service<'_>, layer: &Layer) -> Value {
    let path = format!("/features/collections/{}", layer.id);
    let storage = if layer.native == 4326 {
        CRS84.to_owned()
    } else {
        Crs::Epsg(layer.native).uri()
    };
    json!({
        "id": layer.id,
        "title": layer.title,
        "itemType": "feature",
        "extent": { "spatial": { "bbox": [layer.wgs84_bounds()], "crs": CRS84 } },
        "crs": crs_list(layer),
        "storageCrs": storage,
        "links": [
            {"href": svc.link(&path, &[]), "rel": "self", "type": JSON, "title": layer.title},
            {"href": svc.link(&format!("{path}/items"), &[]), "rel": "items", "type": GEOJSON,
             "title": layer.title},
        ],
    })
}

/// Part 1 `/req/core/query-param-unknown`: a parameter this server does not implement
/// (`filter`, `datetime`, `properties`, ...) is refused, never silently ignored. `f` is only a
/// format hint (GeoJSON is the one format served).
fn known_only(params: &Params, known: &[&str]) -> Result<(), Fail> {
    match params
        .0
        .iter()
        .map(|(key, _)| key.as_str())
        .find(|key| !known.contains(key) && !matches!(*key, TOKEN_PARAM | "f"))
    {
        None => Ok(()),
        Some(key) => Err(Fail::Bad(
            "InvalidParameterValue",
            format!("unsupported query parameter: {key}"),
        )),
    }
}

fn output_crs(params: &Params, layer: &Layer) -> Result<Crs, Fail> {
    let crs = match params.get("crs") {
        None => Crs::Crs84,
        Some(value) => Crs::parse(value)
            .ok_or_else(|| Fail::Bad("InvalidParameterValue", "unknown crs".into()))?,
    };
    if !crs.serves(layer) {
        return Err(Fail::Bad(
            "InvalidParameterValue",
            "crs is not offered by this collection".into(),
        ));
    }
    Ok(crs)
}

pub(crate) struct ItemsQuery {
    pub(crate) crs: Crs,
    pub(crate) bbox: Option<([f64; 4], Crs)>,
    pub(crate) limit: usize,
    pub(crate) offset: i64,
}

impl ItemsQuery {
    pub(crate) fn parse(params: &Params, layer: &Layer) -> Result<Self, Fail> {
        let bad = |message: &str| Fail::Bad("InvalidParameterValue", message.to_owned());
        known_only(params, &["crs", "limit", "offset", "bbox", "bbox-crs"])?;
        let crs = output_crs(params, layer)?;
        // Part 1: a limit above the maximum is served at the maximum.
        let limit = match params.get("limit") {
            None => DEFAULT_LIMIT,
            Some(value) => value
                .parse::<usize>()
                .ok()
                .filter(|limit| *limit >= 1)
                .ok_or_else(|| bad("limit must be a positive integer"))?
                .min(MAX_PAGE),
        };
        let offset = match params.get("offset") {
            None => 0,
            Some(value) => value
                .parse::<i64>()
                .ok()
                .filter(|offset| (0..=MAX_OFFSET).contains(offset))
                .ok_or_else(|| bad("offset out of range"))?,
        };
        let bbox_crs = match params.get("bbox-crs") {
            None => Crs::Crs84,
            Some(value) => Crs::parse(value).ok_or_else(|| bad("unknown bbox-crs"))?,
        };
        let bbox = match params.get("bbox") {
            None => None,
            Some(value) => match parse_bbox(value) {
                Some((bbox, None)) => Some((bbox, bbox_crs)),
                _ => return Err(bad("bbox must be four ordered numbers")),
            },
        };
        Ok(Self {
            crs,
            bbox,
            limit,
            offset,
        })
    }

    /// The query of this page at `offset` (only parameters this server understands).
    fn echo(&self, offset: i64) -> Vec<(&'static str, String)> {
        let mut query = vec![
            ("crs", self.crs.uri()),
            ("limit", self.limit.to_string()),
            ("offset", offset.to_string()),
        ];
        if let Some((bbox, crs)) = self.bbox {
            query.push(("bbox", bbox.map(|v| v.to_string()).join(",")));
            query.push(("bbox-crs", crs.uri()));
        }
        query
    }
}

fn openapi(server: &str) -> Value {
    let get = |summary: &str, parameters: Value| {
        json!({ "get": { "summary": summary, "parameters": parameters,
            "responses": { "200": { "description": summary } } } })
    };
    let collection = json!({"name": "collectionId", "in": "path", "required": true,
        "schema": {"type": "string"}});
    let crs = json!({"name": "crs", "in": "query", "schema": {"type": "string", "format": "uri"}});
    json!({
        "openapi": "3.0.3",
        "info": { "title": "OpenVietGIS OGC API - Features", "version": "1.0.0" },
        "servers": [{ "url": server }],
        "components": { "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } } },
        "security": [{ "bearer": [] }],
        "paths": {
            "/": get("Landing page", json!([])),
            "/conformance": get("Conformance classes", json!([])),
            "/collections": get("Published layers", json!([])),
            "/collections/{collectionId}": get("One published layer", json!([collection.clone()])),
            "/collections/{collectionId}/items": get("Features", json!([
                collection.clone(),
                {"name": "limit", "in": "query",
                 "schema": {"type": "integer", "minimum": 1, "maximum": MAX_PAGE,
                            "default": DEFAULT_LIMIT}},
                {"name": "offset", "in": "query",
                 "schema": {"type": "integer", "minimum": 0, "maximum": MAX_OFFSET}},
                {"name": "bbox", "in": "query", "style": "form", "explode": false,
                 "schema": {"type": "array", "minItems": 4, "maxItems": 4,
                            "items": {"type": "number"}}},
                {"name": "bbox-crs", "in": "query",
                 "schema": {"type": "string", "format": "uri"}},
                crs.clone(),
            ])),
            "/collections/{collectionId}/items/{featureId}": get("One feature", json!([
                collection,
                {"name": "featureId", "in": "path", "required": true, "schema": {"type": "string"}},
                crs,
            ])),
        },
    })
}
