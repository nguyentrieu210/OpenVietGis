//! WFS 2.0.0 basic, key-value-pair GET encoding: GetCapabilities, DescribeFeatureType and
//! GetFeature (GML 3.2 or GeoJSON) with SRSNAME, BBOX and COUNT/STARTINDEX paging.

use std::fmt::Write as _;

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use ovg_core::timestamp::{SecondsFormat, Timestamp};
use serde_json::{json, Value};
use uuid::Uuid;

use super::features::feature;
use super::{kvp_request, open, parse_bbox, respond, scalar_text, xml, Crs, Fail, Layer, Params};
use super::{Service, MAX_OFFSET, MAX_PAGE};
use crate::AppState;

const XML: &str = "text/xml; charset=utf-8";
pub(crate) const GML: &str = "application/gml+xml; version=3.2";
const GEOJSON: &str = "application/geo+json";
pub(crate) const NAMESPACE: &str = "urn:openvietgis:ogc";
/// The geometry property; the hyphen keeps it apart from every field id.
pub(crate) const GEOMETRY: &str = "ovg-geometry";
const VERSIONS: [&str; 2] = ["2.0.0", "2.0.2"];
const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;

fn render(result: Result<Response, Fail>) -> Response {
    match result {
        Ok(response) => response,
        Err(fail) => match fail.split() {
            Err(response) => *response,
            Ok((status, code, message)) => respond(status, XML, exception(code, &message)),
        },
    }
}

pub(crate) fn exception(code: &str, message: &str) -> String {
    format!(
        r#"{HEADER}<ows:ExceptionReport xmlns:ows="http://www.opengis.net/ows/1.1" version="2.0.0" xml:lang="en"><ows:Exception exceptionCode="{}"><ows:ExceptionText>{}</ows:ExceptionText></ows:Exception></ows:ExceptionReport>"#,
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
            let response = match kvp_request(&svc.params, "WFS", &VERSIONS)?.as_str() {
                "getcapabilities" => {
                    let layers = svc.layers(None).await?;
                    respond(
                        StatusCode::OK,
                        XML,
                        capabilities(&svc.endpoint("/wfs"), &layers),
                    )
                }
                "describefeaturetype" => {
                    let names = type_names_param(&svc.params).map(type_names).transpose()?;
                    let layers = match names {
                        None => svc.layers(None).await?,
                        Some(ids) => {
                            let mut layers = Vec::with_capacity(ids.len());
                            for id in ids {
                                layers.push(named(&mut svc, id).await?);
                            }
                            layers
                        }
                    };
                    respond(StatusCode::OK, XML, describe(&layers))
                }
                "getfeature" => get_feature(&mut svc).await?,
                _ => return Err(bad("OperationNotSupported", "unsupported WFS request")),
            };
            svc.finish().await?;
            Ok(response)
        }
        .await,
    )
}

async fn get_feature(svc: &mut Service<'_>) -> Result<Response, Fail> {
    let query = FeatureQuery::parse(&svc.params)?;
    let layer = named(svc, query.layer).await?;
    if !query.crs.serves(&layer) {
        return Err(bad(
            "InvalidParameterValue",
            "SRSNAME is not offered by this feature type",
        ));
    }
    let timestamp = Timestamp::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    if query.hits {
        return Ok(respond(StatusCode::OK, GML, hits(&timestamp)));
    }
    let window = super::window(&layer, query.crs, query.bbox, query.start, query.count)?;
    let mut rows = svc.features(&layer, query.crs.code(), &window).await?;
    let more = rows.len() > query.count;
    rows.truncate(query.count);
    let next = super::next_offset(more, query.start, query.count)
        .map(|start| svc.link("/wfs", &query.echo(start)));
    if query.json {
        // GeoJSON is always x/y (RFC 7946), whatever the SRSNAME axis order.
        let features: Vec<Value> = rows.into_iter().map(|row| feature(row, false)).collect();
        let mut body = json!({
            "type": "FeatureCollection",
            "timeStamp": timestamp,
            "numberReturned": features.len(),
            "features": features,
        });
        if let Some(next) = next {
            body["links"] = json!([{ "href": next, "rel": "next", "type": GEOJSON }]);
        }
        return Ok(respond(StatusCode::OK, GEOJSON, body.to_string()));
    }
    Ok(respond(
        StatusCode::OK,
        GML,
        feature_collection(&layer, &rows, query.crs, next.as_deref(), &timestamp),
    ))
}

/// A published layer by type name; anything else is an unknown type name.
async fn named(svc: &mut Service<'_>, id: Uuid) -> Result<Layer, Fail> {
    svc.layer(id).await.map_err(|fail| match fail {
        Fail::NotFound(_) => bad("InvalidParameterValue", "unknown type name"),
        other => other,
    })
}

fn type_names_param(params: &Params) -> Option<&str> {
    params.kvp("TYPENAMES").or_else(|| params.kvp("TYPENAME"))
}

/// Comma-separated `[prefix:]layer_<hex>` names, de-duplicated in order.
pub(crate) fn type_names(value: &str) -> Result<Vec<Uuid>, Fail> {
    let mut ids = Vec::new();
    for name in value.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let id = Layer::parse_name(name)
            .ok_or_else(|| bad("InvalidParameterValue", "unknown type name"))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() || ids.len() as i64 > ovg_storage::ogc::MAX_PUBLISHED_LAYERS {
        return Err(bad(
            "InvalidParameterValue",
            "TYPENAMES lists no or too many types",
        ));
    }
    Ok(ids)
}

/// `urn:ogc:def:crs:...` name of a CRS, as WFS 2.0 clients expect.
pub(crate) fn srs_urn(crs: Crs) -> String {
    match crs {
        Crs::Crs84 => "urn:ogc:def:crs:OGC:1.3:CRS84".to_owned(),
        Crs::Epsg(code) => format!("urn:ogc:def:crs:EPSG::{code}"),
    }
}

#[derive(Debug)]
pub(crate) struct FeatureQuery {
    pub(crate) layer: Uuid,
    pub(crate) crs: Crs,
    pub(crate) bbox: Option<([f64; 4], Crs)>,
    pub(crate) count: usize,
    pub(crate) start: i64,
    pub(crate) json: bool,
    pub(crate) hits: bool,
}

impl FeatureQuery {
    pub(crate) fn parse(params: &Params) -> Result<Self, Fail> {
        // Silently ignoring these would return the wrong features or order.
        for name in [
            "FILTER",
            "RESOURCEID",
            "STOREDQUERY_ID",
            "SORTBY",
            "PROPERTYNAME",
        ] {
            if params.kvp(name).is_some() {
                return Err(Fail::Bad(
                    "OptionNotSupported",
                    format!("{name} is not supported"),
                ));
            }
        }
        let names = type_names_param(params)
            .ok_or_else(|| bad("MissingParameterValue", "TYPENAMES is required"))?;
        let layer = match type_names(names)?.as_slice() {
            [one] => *one,
            _ => {
                return Err(bad(
                    "InvalidParameterValue",
                    "exactly one type name is supported",
                ))
            }
        };
        let crs = match params.kvp("SRSNAME") {
            None => Crs::Epsg(4326),
            Some(value) => {
                Crs::parse(value).ok_or_else(|| bad("InvalidParameterValue", "unknown SRSNAME"))?
            }
        };
        let count = match params.kvp("COUNT").or_else(|| params.kvp("MAXFEATURES")) {
            None => MAX_PAGE,
            Some(value) => value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|count| *count >= 1)
                .ok_or_else(|| bad("InvalidParameterValue", "COUNT must be a positive integer"))?
                .min(MAX_PAGE),
        };
        let start = match params.kvp("STARTINDEX") {
            None => 0,
            Some(value) => value
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|start| (0..=MAX_OFFSET).contains(start))
                .ok_or_else(|| bad("InvalidParameterValue", "STARTINDEX out of range"))?,
        };
        let bbox = match params.kvp("BBOX") {
            None => None,
            Some(value) => {
                let (bbox, bbox_crs) = parse_bbox(value).ok_or_else(|| {
                    bad(
                        "InvalidParameterValue",
                        "BBOX must be four ordered numbers and a CRS",
                    )
                })?;
                let bbox_crs = match bbox_crs {
                    None => crs,
                    Some(name) => Crs::parse(name)
                        .ok_or_else(|| bad("InvalidParameterValue", "unknown BBOX CRS"))?,
                };
                Some((bbox, bbox_crs))
            }
        };
        let json = match params.kvp("OUTPUTFORMAT").map(str::to_ascii_lowercase) {
            None => false,
            Some(format) if format.contains("json") => true,
            Some(format)
                if format == "gml32" || (format.contains("gml") && format.contains("3.2")) =>
            {
                false
            }
            Some(_) => return Err(bad("InvalidParameterValue", "unsupported OUTPUTFORMAT")),
        };
        let hits = match params.kvp("RESULTTYPE") {
            None => false,
            Some(value) if value.eq_ignore_ascii_case("results") => false,
            Some(value) if value.eq_ignore_ascii_case("hits") => true,
            Some(_) => {
                return Err(bad(
                    "InvalidParameterValue",
                    "RESULTTYPE must be results or hits",
                ))
            }
        };
        Ok(Self {
            layer,
            crs,
            bbox,
            count,
            start,
            json,
            hits,
        })
    }

    /// This query at another STARTINDEX (the `next` link).
    fn echo(&self, start: i64) -> Vec<(&'static str, String)> {
        let mut query = vec![
            ("SERVICE", "WFS".to_owned()),
            ("VERSION", "2.0.0".to_owned()),
            ("REQUEST", "GetFeature".to_owned()),
            ("TYPENAMES", format!("ovg:layer_{}", self.layer.simple())),
            ("SRSNAME", srs_urn(self.crs)),
            ("COUNT", self.count.to_string()),
            ("STARTINDEX", start.to_string()),
        ];
        if let Some((bbox, crs)) = self.bbox {
            let numbers = bbox.map(|v| v.to_string()).join(",");
            query.push(("BBOX", format!("{numbers},{}", srs_urn(crs))));
        }
        if self.json {
            query.push(("OUTPUTFORMAT", "application/json".to_owned()));
        }
        query
    }
}

// ----- Documents (pure, so the XML is testable without a database) -----

pub(crate) fn capabilities(endpoint: &str, layers: &[Layer]) -> String {
    let get = format!(
        r#"<ows:DCP><ows:HTTP><ows:Get xlink:href="{}"/></ows:HTTP></ows:DCP>"#,
        xml(endpoint)
    );
    let allowed = |name: &str, values: &[&str]| {
        let values: String = values
            .iter()
            .map(|v| format!("<ows:Value>{}</ows:Value>", xml(v)))
            .collect();
        format!(
            r#"<ows:Parameter name="{name}"><ows:AllowedValues>{values}</ows:AllowedValues></ows:Parameter>"#
        )
    };
    let mut out = format!(
        r#"{HEADER}<wfs:WFS_Capabilities version="2.0.0" xmlns:wfs="http://www.opengis.net/wfs/2.0" xmlns:ows="http://www.opengis.net/ows/1.1" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:ovg="{NAMESPACE}"><ows:ServiceIdentification><ows:Title>OpenVietGIS WFS</ows:Title><ows:ServiceType>WFS</ows:ServiceType><ows:ServiceTypeVersion>2.0.0</ows:ServiceTypeVersion></ows:ServiceIdentification><ows:OperationsMetadata>"#
    );
    let _ = write!(
        out,
        r#"<ows:Operation name="GetCapabilities">{get}{}</ows:Operation><ows:Operation name="DescribeFeatureType">{get}</ows:Operation><ows:Operation name="GetFeature">{get}{}{}</ows:Operation>"#,
        allowed("AcceptVersions", &VERSIONS),
        allowed("outputFormat", &[GML, "application/json"]),
        allowed("resultType", &["results", "hits"]),
    );
    let count_default = MAX_PAGE.to_string();
    for (name, value) in [
        ("ImplementsBasicWFS", "FALSE"),
        ("ImplementsTransactionalWFS", "FALSE"),
        ("ImplementsLockingWFS", "FALSE"),
        ("KVPEncoding", "TRUE"),
        ("XMLEncoding", "FALSE"),
        ("SOAPEncoding", "FALSE"),
        ("ImplementsInheritance", "FALSE"),
        ("ImplementsRemoteResolve", "FALSE"),
        ("ImplementsResultPaging", "TRUE"),
        ("ImplementsStandardJoins", "FALSE"),
        ("ImplementsSpatialJoins", "FALSE"),
        ("ImplementsTemporalJoins", "FALSE"),
        ("ImplementsFeatureVersioning", "FALSE"),
        ("ManageStoredQueries", "FALSE"),
        ("CountDefault", count_default.as_str()),
    ] {
        let _ = write!(
            out,
            r#"<ows:Constraint name="{name}"><ows:NoValues/><ows:DefaultValue>{value}</ows:DefaultValue></ows:Constraint>"#
        );
    }
    out.push_str("</ows:OperationsMetadata><wfs:FeatureTypeList>");
    for layer in layers {
        let [west, south, east, north] = layer.wgs84_bounds();
        let _ = write!(
            out,
            "<wfs:FeatureType><wfs:Name>ovg:{}</wfs:Name><wfs:Title>{}</wfs:Title>\
             <wfs:DefaultCRS>{}</wfs:DefaultCRS>",
            layer.name(),
            xml(&layer.title),
            srs_urn(Crs::Epsg(4326)),
        );
        if layer.native != 4326 {
            let _ = write!(
                out,
                "<wfs:OtherCRS>{}</wfs:OtherCRS>",
                srs_urn(Crs::Epsg(layer.native))
            );
        }
        let _ = write!(
            out,
            "<ows:WGS84BoundingBox><ows:LowerCorner>{west} {south}</ows:LowerCorner>\
             <ows:UpperCorner>{east} {north}</ows:UpperCorner></ows:WGS84BoundingBox></wfs:FeatureType>"
        );
    }
    out.push_str("</wfs:FeatureTypeList></wfs:WFS_Capabilities>");
    out
}

/// GML 3.2 application schema of `layers`.
pub(crate) fn describe(layers: &[Layer]) -> String {
    let mut out = format!(
        r#"{HEADER}<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:ovg="{NAMESPACE}" targetNamespace="{NAMESPACE}" elementFormDefault="qualified" version="1.0"><xsd:import namespace="http://www.opengis.net/gml/3.2" schemaLocation="http://schemas.opengis.net/gml/3.2.1/gml.xsd"/>"#
    );
    for layer in layers {
        let name = layer.name();
        let geometry = match layer.family.as_str() {
            "Point" => "gml:PointPropertyType",
            "LineString" => "gml:CurvePropertyType",
            _ => "gml:SurfacePropertyType",
        };
        let _ = write!(
            out,
            r#"<xsd:complexType name="{name}Type"><xsd:complexContent><xsd:extension base="gml:AbstractFeatureType"><xsd:sequence><xsd:element name="{GEOMETRY}" type="{geometry}" minOccurs="0"/>"#
        );
        for (field, _, kind) in &layer.fields {
            let kind = match kind.as_str() {
                "integer" => "xsd:long",
                "decimal" => "xsd:decimal",
                "boolean" => "xsd:boolean",
                "timestamp" => "xsd:dateTime",
                _ => "xsd:string",
            };
            let _ = write!(
                out,
                r#"<xsd:element name="{}" type="{kind}" minOccurs="0"/>"#,
                xml(field)
            );
        }
        let _ = write!(
            out,
            r#"</xsd:sequence></xsd:extension></xsd:complexContent></xsd:complexType><xsd:element name="{name}" type="ovg:{name}Type" substitutionGroup="gml:AbstractFeature"/>"#
        );
    }
    out.push_str("</xsd:schema>");
    out
}

fn hits(timestamp: &str) -> String {
    format!(
        r#"{HEADER}<wfs:FeatureCollection xmlns:wfs="http://www.opengis.net/wfs/2.0" timeStamp="{timestamp}" numberMatched="unknown" numberReturned="0"/>"#
    )
}

/// A GML 3.2 `wfs:FeatureCollection` of catalog rows already read in `crs` (x/y).
pub(crate) fn feature_collection(
    layer: &Layer,
    rows: &[Value],
    crs: Crs,
    next: Option<&str>,
    timestamp: &str,
) -> String {
    let name = layer.name();
    let srs = srs_urn(crs);
    let mut out = format!(
        r#"{HEADER}<wfs:FeatureCollection xmlns:wfs="http://www.opengis.net/wfs/2.0" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:ovg="{NAMESPACE}" timeStamp="{timestamp}" numberMatched="unknown" numberReturned="{}""#,
        rows.len()
    );
    if let Some(next) = next {
        let _ = write!(out, r#" next="{}""#, xml(next));
    }
    out.push('>');
    for row in rows {
        let id = gml_id(&name, row["feature_id"].as_str().unwrap_or_default());
        let _ = write!(out, r#"<wfs:member><ovg:{name} gml:id="{id}">"#);
        if row["geometry"].is_object() {
            let _ = write!(out, "<ovg:{GEOMETRY}>");
            let mut gml = Gml {
                out: &mut out,
                id,
                serial: 0,
                swap: crs.lat_first(),
            };
            gml.geometry(&row["geometry"], &srs);
            let _ = write!(out, "</ovg:{GEOMETRY}>");
        }
        for (field, _, _) in &layer.fields {
            let value = &row["attributes"][field.as_str()];
            if !value.is_null() {
                let _ = write!(
                    out,
                    "<ovg:{field}>{}</ovg:{field}>",
                    xml(&scalar_text(value))
                );
            }
        }
        let _ = write!(out, "</ovg:{name}></wfs:member>");
    }
    out.push_str("</wfs:FeatureCollection>");
    out
}

/// `gml:id` (an NCName) of one feature.
fn gml_id(layer: &str, feature_id: &str) -> String {
    let local: String = feature_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{layer}.{local}")
}

/// GML 3.2 writer for the catalog's Point, LineString and Polygon geometries.
struct Gml<'a> {
    out: &'a mut String,
    id: String,
    serial: usize,
    swap: bool,
}

impl Gml<'_> {
    fn geometry(&mut self, geometry: &Value, srs: &str) {
        let coordinates = &geometry["coordinates"];
        match geometry["type"].as_str() {
            Some("Point") => {
                self.open("Point", srs);
                let pos = self.positions(std::slice::from_ref(coordinates));
                let _ = write!(self.out, "<gml:pos>{pos}</gml:pos></gml:Point>");
            }
            Some("LineString") => {
                self.open("LineString", srs);
                let list = self.positions(coordinates.as_array().map_or(&[][..], Vec::as_slice));
                let _ = write!(
                    self.out,
                    "<gml:posList>{list}</gml:posList></gml:LineString>"
                );
            }
            Some("Polygon") => {
                self.open("Polygon", srs);
                for (index, ring) in coordinates.as_array().into_iter().flatten().enumerate() {
                    let tag = if index == 0 { "exterior" } else { "interior" };
                    let list = self.positions(ring.as_array().map_or(&[][..], Vec::as_slice));
                    let _ = write!(
                        self.out,
                        "<gml:{tag}><gml:LinearRing><gml:posList>{list}</gml:posList></gml:LinearRing></gml:{tag}>"
                    );
                }
                self.out.push_str("</gml:Polygon>");
            }
            _ => {}
        }
    }

    fn open(&mut self, tag: &str, srs: &str) {
        self.serial += 1;
        let _ = write!(
            self.out,
            r#"<gml:{tag} gml:id="{}.g{}" srsName="{srs}">"#,
            self.id, self.serial
        );
    }

    /// Space-separated positions in the CRS axis order.
    fn positions(&self, positions: &[Value]) -> String {
        let mut text = String::new();
        for position in positions {
            let (Some(x), Some(y)) = (position[0].as_f64(), position[1].as_f64()) else {
                continue;
            };
            let (a, b) = if self.swap { (y, x) } else { (x, y) };
            if !text.is_empty() {
                text.push(' ');
            }
            let _ = write!(text, "{a} {b}");
        }
        text
    }
}
