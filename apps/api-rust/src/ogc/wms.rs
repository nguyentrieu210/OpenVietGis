//! WMS 1.3.0: GetCapabilities, GetMap (PNG drawn by the print renderer with each layer's saved
//! style) and GetFeatureInfo (JSON or plain text).

use std::fmt::Write as _;

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use ovg_core::AppError;
use ovg_storage::catalog::FeatureWindow;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{bbox_xy, kvp_request, open, parse_bbox, respond, scalar_text, xml, Crs, Fail};
use super::{Layer, Params, Service};
use crate::cartography::renderer::render_wms_png;
use crate::AppState;

const XML: &str = "text/xml; charset=utf-8";
const PNG: &str = "image/png";
pub(crate) const MAX_SIZE: u32 = 2048;
pub(crate) const MAX_LAYERS: usize = 10;
/// Features one layer may draw into one map; a denser view is refused, never cut silently.
pub(crate) const MAX_FEATURES: usize = 2500;
const MAX_INFO: usize = 50;
/// GetFeatureInfo search radius around the clicked pixel.
const PICK_PX: f64 = 5.0;
const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;

fn render(result: Result<Response, Fail>) -> Response {
    match result {
        Ok(response) => response,
        Err(fail) => match fail.split() {
            Err(response) => *response,
            Ok((status, code, message)) => {
                let code = if code == "NotFound" {
                    "LayerNotDefined"
                } else {
                    code
                };
                respond(status, XML, exception(code, &message))
            }
        },
    }
}

pub(crate) fn exception(code: &str, message: &str) -> String {
    format!(
        r#"{HEADER}<ServiceExceptionReport version="1.3.0" xmlns="http://www.opengis.net/ogc"><ServiceException code="{}">{}</ServiceException></ServiceExceptionReport>"#,
        xml(code),
        xml(message)
    )
}

fn bad(code: &'static str, message: &str) -> Fail {
    Fail::Bad(code, message.to_owned())
}

pub(super) async fn service(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    request: Request,
) -> Response {
    render(
        async {
            let mut svc = open(&state, org, project, request).await?;
            match kvp_request(&svc.params, "WMS", &["1.3.0"])?.as_str() {
                "getcapabilities" => {
                    let layers = svc.layers(None).await?;
                    let body = capabilities(&svc.endpoint("/wms"), &layers);
                    svc.finish().await?;
                    Ok(respond(StatusCode::OK, XML, body))
                }
                "getmap" => get_map(svc).await,
                "getfeatureinfo" => feature_info(svc).await,
                _ => Err(bad("OperationNotSupported", "unsupported WMS request")),
            }
        }
        .await,
    )
}

async fn get_map(mut svc: Service<'_>) -> Result<Response, Fail> {
    let query = MapQuery::parse(&svc.params, true)?;
    let layers = load(&mut svc, &query.layers, query.crs).await?;
    let window = FeatureWindow {
        bbox: Some(query.bbox),
        bbox_native: false,
        offset: 0,
        limit: MAX_FEATURES,
    };
    let mut paint = Vec::with_capacity(layers.len());
    for layer in &layers {
        let rows = svc.features(layer, query.crs.code(), &window).await?;
        if rows.len() > MAX_FEATURES {
            return Err(Fail::Bad(
                "InvalidParameterValue",
                format!(
                    "{} has more than {MAX_FEATURES} features in this view; zoom in",
                    layer.name()
                ),
            ));
        }
        let mut style = ovg_storage::cartography::get_layer_style(&mut svc.read, layer.id)
            .await
            .map_err(Fail::Domain)?;
        let style = Some(style["style"].take()).filter(|s| !s.is_null());
        paint.push((style, rows));
    }
    // Release the read transaction before the CPU-bound drawing.
    svc.finish().await?;
    let MapQuery {
        width,
        height,
        bbox,
        transparent,
        ..
    } = query;
    let png = tokio::task::spawn_blocking(move || {
        render_wms_png(width, height, bbox, &paint, transparent)
    })
    .await
    .map_err(|_| Fail::Domain(AppError::internal("WMS map rendering stopped")))?
    .map_err(Fail::Domain)?;
    Ok(respond(StatusCode::OK, PNG, png))
}

async fn feature_info(mut svc: Service<'_>) -> Result<Response, Fail> {
    let query = InfoQuery::parse(&svc.params)?;
    let layers = load(&mut svc, &query.layers, query.map.crs).await?;
    let window = FeatureWindow {
        bbox: Some(query.pick_box()),
        bbox_native: false,
        offset: 0,
        limit: query.count,
    };
    let mut found = Vec::with_capacity(layers.len());
    for layer in &layers {
        let mut rows = svc.features(layer, query.map.crs.code(), &window).await?;
        rows.truncate(query.count);
        found.push((layer, rows));
    }
    svc.finish().await?;
    Ok(if query.json {
        respond(
            StatusCode::OK,
            "application/json",
            info_json(&found).to_string(),
        )
    } else {
        respond(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            info_text(&found),
        )
    })
}

/// The named, published layers; each must be drawable in `crs`.
async fn load(svc: &mut Service<'_>, ids: &[Uuid], crs: Crs) -> Result<Vec<Layer>, Fail> {
    let mut layers = Vec::with_capacity(ids.len());
    for id in ids {
        let layer = svc.layer(*id).await.map_err(|fail| match fail {
            Fail::NotFound(_) => bad("LayerNotDefined", "layer not defined"),
            other => other,
        })?;
        if !crs.serves(&layer) {
            return Err(bad(
                "InvalidCRS",
                "CRS is not offered by every requested layer",
            ));
        }
        layers.push(layer);
    }
    Ok(layers)
}

/// Comma-separated layer names (1 to `MAX_LAYERS`).
fn layer_list(value: Option<&str>, parameter: &str) -> Result<Vec<Uuid>, Fail> {
    let names: Vec<&str> = value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return Err(Fail::Bad(
            "MissingParameterValue",
            format!("{parameter} is required"),
        ));
    }
    if names.len() > MAX_LAYERS {
        return Err(Fail::Bad(
            "InvalidParameterValue",
            format!("at most {MAX_LAYERS} layers per request"),
        ));
    }
    names
        .into_iter()
        .map(|name| {
            Layer::parse_name(name).ok_or_else(|| bad("LayerNotDefined", "layer not defined"))
        })
        .collect()
}

#[derive(Debug)]
pub(crate) struct MapQuery {
    pub(crate) layers: Vec<Uuid>,
    pub(crate) crs: Crs,
    /// x/y in `crs`, whatever the request's axis order.
    pub(crate) bbox: [f64; 4],
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) transparent: bool,
}

impl MapQuery {
    /// GetMap parameters; `image` checks FORMAT (GetFeatureInfo does not need it).
    pub(crate) fn parse(params: &Params, image: bool) -> Result<Self, Fail> {
        let layers = layer_list(params.kvp("LAYERS"), "LAYERS")?;
        if params.kvp("STYLES").is_some_and(|styles| {
            styles
                .split(',')
                .map(str::trim)
                .any(|style| !style.is_empty() && !style.eq_ignore_ascii_case("default"))
        }) {
            return Err(bad("StyleNotDefined", "only the default style is offered"));
        }
        let crs = params
            .kvp("CRS")
            .ok_or_else(|| bad("MissingParameterValue", "CRS is required"))?;
        let crs = Crs::parse(crs).ok_or_else(|| bad("InvalidCRS", "unknown CRS"))?;
        let bbox = params
            .kvp("BBOX")
            .and_then(parse_bbox)
            .and_then(|(bbox, suffix)| suffix.is_none().then_some(bbox))
            .ok_or_else(|| bad("InvalidParameterValue", "BBOX must be four ordered numbers"))?;
        let size = |name: &str| {
            params
                .kvp(name)
                .and_then(|value| value.trim().parse::<u32>().ok())
                .filter(|value| (1..=MAX_SIZE).contains(value))
                .ok_or_else(|| {
                    Fail::Bad(
                        "InvalidParameterValue",
                        format!("WIDTH and HEIGHT must be 1 to {MAX_SIZE}"),
                    )
                })
        };
        let (width, height) = (size("WIDTH")?, size("HEIGHT")?);
        if image
            && !params
                .kvp("FORMAT")
                .unwrap_or(PNG)
                .trim()
                .to_ascii_lowercase()
                .starts_with(PNG)
        {
            return Err(bad("InvalidFormat", "only image/png is offered"));
        }
        let transparent = match params.kvp("TRANSPARENT").map(str::trim) {
            None => false,
            Some(value) if value.eq_ignore_ascii_case("TRUE") => true,
            Some(value) if value.eq_ignore_ascii_case("FALSE") => false,
            Some(_) => {
                return Err(bad(
                    "InvalidParameterValue",
                    "TRANSPARENT must be TRUE or FALSE",
                ))
            }
        };
        Ok(Self {
            layers,
            crs,
            bbox: bbox_xy(bbox, crs),
            width,
            height,
            transparent,
        })
    }
}

#[derive(Debug)]
pub(crate) struct InfoQuery {
    pub(crate) map: MapQuery,
    /// QUERY_LAYERS, each also in LAYERS.
    pub(crate) layers: Vec<Uuid>,
    pub(crate) i: u32,
    pub(crate) j: u32,
    pub(crate) count: usize,
    pub(crate) json: bool,
}

impl InfoQuery {
    pub(crate) fn parse(params: &Params) -> Result<Self, Fail> {
        let map = MapQuery::parse(params, false)?;
        let layers = layer_list(params.kvp("QUERY_LAYERS"), "QUERY_LAYERS")?;
        if layers.iter().any(|id| !map.layers.contains(id)) {
            return Err(bad(
                "LayerNotDefined",
                "QUERY_LAYERS must be listed in LAYERS",
            ));
        }
        let pixel = |name: &str, size: u32| {
            params
                .kvp(name)
                .and_then(|value| value.trim().parse::<u32>().ok())
                .filter(|value| *value < size)
                .ok_or_else(|| bad("InvalidPoint", "I and J must lie inside the map"))
        };
        let (i, j) = (pixel("I", map.width)?, pixel("J", map.height)?);
        let count = match params.kvp("FEATURE_COUNT") {
            None => 1,
            Some(value) => value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|count| *count >= 1)
                .ok_or_else(|| bad("InvalidParameterValue", "FEATURE_COUNT must be positive"))?
                .min(MAX_INFO),
        };
        let json = match params
            .kvp("INFO_FORMAT")
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref()
        {
            None | Some("application/json" | "application/geo+json") => true,
            Some("text/plain") => false,
            Some(_) => {
                return Err(bad(
                    "InvalidFormat",
                    "INFO_FORMAT must be application/json or text/plain",
                ))
            }
        };
        Ok(Self {
            map,
            layers,
            i,
            j,
            count,
            json,
        })
    }

    /// The search box around the clicked pixel centre, x/y in the map CRS.
    pub(crate) fn pick_box(&self) -> [f64; 4] {
        let [x0, y0, x1, y1] = self.map.bbox;
        let rx = (x1 - x0) / f64::from(self.map.width);
        let ry = (y1 - y0) / f64::from(self.map.height);
        let x = x0 + (f64::from(self.i) + 0.5) * rx;
        let y = y1 - (f64::from(self.j) + 0.5) * ry;
        [
            x - PICK_PX * rx,
            y - PICK_PX * ry,
            x + PICK_PX * rx,
            y + PICK_PX * ry,
        ]
    }
}

fn info_json(found: &[(&Layer, Vec<Value>)]) -> Value {
    let features: Vec<Value> = found
        .iter()
        .flat_map(|(layer, rows)| {
            rows.iter().map(move |row| {
                json!({
                    "type": "Feature",
                    "id": row["feature_id"],
                    "layer": layer.name(),
                    "layer_title": layer.title,
                    "geometry": row["geometry"],
                    "properties": row["attributes"],
                })
            })
        })
        .collect();
    json!({ "type": "FeatureCollection", "features": features })
}

fn info_text(found: &[(&Layer, Vec<Value>)]) -> String {
    let mut out = String::new();
    for (layer, rows) in found {
        let _ = writeln!(out, "Layer '{}' ({})", layer.title, layer.name());
        if rows.is_empty() {
            out.push_str("  no features\n");
        }
        for row in rows {
            let _ = writeln!(
                out,
                "  Feature {}",
                row["feature_id"].as_str().unwrap_or_default()
            );
            for (field, label, _) in &layer.fields {
                let value = &row["attributes"][field.as_str()];
                let text = if value.is_null() {
                    String::new()
                } else {
                    scalar_text(value)
                };
                let _ = writeln!(out, "    {label} = {text}");
            }
        }
    }
    out
}

pub(crate) fn capabilities(endpoint: &str, layers: &[Layer]) -> String {
    let resource = format!(
        r#"<OnlineResource xlink:type="simple" xlink:href="{}"/>"#,
        xml(endpoint)
    );
    let dcp = format!("<DCPType><HTTP><Get>{resource}</Get></HTTP></DCPType>");
    let mut out = format!(
        r#"{HEADER}<WMS_Capabilities version="1.3.0" xmlns="http://www.opengis.net/wms" xmlns:xlink="http://www.w3.org/1999/xlink"><Service><Name>WMS</Name><Title>OpenVietGIS WMS</Title>{resource}<LayerLimit>{MAX_LAYERS}</LayerLimit><MaxWidth>{MAX_SIZE}</MaxWidth><MaxHeight>{MAX_SIZE}</MaxHeight></Service><Capability><Request><GetCapabilities><Format>text/xml</Format>{dcp}</GetCapabilities><GetMap><Format>{PNG}</Format>{dcp}</GetMap><GetFeatureInfo><Format>application/json</Format><Format>text/plain</Format>{dcp}</GetFeatureInfo></Request><Exception><Format>XML</Format></Exception><Layer><Title>OpenVietGIS</Title><CRS>CRS:84</CRS><CRS>EPSG:4326</CRS>"#
    );
    let union = layers
        .iter()
        .map(Layer::wgs84_bounds)
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
        .unwrap_or([-180.0, -90.0, 180.0, 90.0]);
    geographic_box(&mut out, union);
    for layer in layers {
        let _ = write!(
            out,
            r#"<Layer queryable="1"><Name>{}</Name><Title>{}</Title>"#,
            layer.name(),
            xml(&layer.title)
        );
        if layer.native != 4326 {
            let _ = write!(out, "<CRS>EPSG:{}</CRS>", layer.native);
        }
        geographic_box(&mut out, layer.wgs84_bounds());
        out.push_str("</Layer>");
    }
    out.push_str("</Layer></Capability></WMS_Capabilities>");
    out
}

fn geographic_box(out: &mut String, [west, south, east, north]: [f64; 4]) {
    let _ = write!(
        out,
        "<EX_GeographicBoundingBox><westBoundLongitude>{west}</westBoundLongitude>\
         <eastBoundLongitude>{east}</eastBoundLongitude><southBoundLatitude>{south}</southBoundLatitude>\
         <northBoundLatitude>{north}</northBoundLatitude></EX_GeographicBoundingBox>"
    );
}
