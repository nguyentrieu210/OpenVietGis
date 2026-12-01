//! R2010 model-space exports for CAD, connectors and labeled points.
use crate::connectors::transfer_worker::WorkerError;
use crate::transfers::codec::{push_float, Geom};
use ovg_storage::editing::{domain::geometry_wkt, EditError};
use serde::Deserialize;
use serde_json::Value;
use std::io::Write;

// Blank R2010 model space, with the required tables, block records and dictionaries.
// All template handles are below FE. 17 owns model-space entities and 1 owns layers.
const TEMPLATE: &str = include_str!("cad_r2010.tpl");
const FIRST_ENTITY: usize = 0x100;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Unit {
    Meter,
    Centimeter,
    Millimeter,
}

#[derive(Deserialize)]
pub(crate) struct CadExport {
    pub layer_name: String,
    pub features: Vec<Value>,
    pub units: Unit,
}

pub(crate) async fn export(
    features: Vec<Value>,
    layer_name: String,
    units: &str,
) -> Result<(Vec<u8>, String, i64), EditError> {
    let mut req = serde_json::json!({"action":"cad_dxf", "format":"dxf", "layer_name":layer_name, "units":units});
    req["features"] = Value::Array(features);
    let artifact = crate::connectors::transfer_worker::run_export(req)
        .await
        .map_err(|err| match err.code {
            Some(code) => EditError::validation(code, err.message),
            None if err.status.is_server_error()
                && err.status != axum::http::StatusCode::SERVICE_UNAVAILABLE =>
            {
                EditError::Internal(err.message)
            }
            None => EditError::detail(err.status.as_u16(), err.message),
        })?;
    let size = artifact.bytes.len() as i64;
    Ok((artifact.bytes, artifact.sha256, size))
}

impl Unit {
    fn encoding(self) -> (u8, f64) {
        match self {
            Self::Meter => (6, 1.0),
            Self::Centimeter => (5, 100.0),
            Self::Millimeter => (4, 1000.0),
        }
    }
}

pub(crate) enum Profile<'a> {
    Cad(Unit),
    Connector(&'a str),
}

pub(crate) fn write(
    out: &mut impl Write,
    layer: &str,
    features: &[Value],
    profile: Profile<'_>,
) -> Result<(), WorkerError> {
    let (limit, unit, expected_family) = match profile {
        Profile::Cad(unit) => (10_000, unit, None),
        Profile::Connector(family) => (50_000, Unit::Meter, Some(family)),
    };
    if features.is_empty() || features.len() > limit {
        return Err(WorkerError::coded(
            "CAD_FEATURE_LIMIT",
            &format!("DXF export requires 1–{limit} features"),
        ));
    }
    let mut name: String = layer
        .chars()
        .take(48)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        name.push_str("GIS");
    }
    let (code, scale) = unit.encoding();
    write_document(out, &name, code, features.len(), |out| {
        let mut total = 0;
        for (index, feature) in features.iter().enumerate() {
            let geom = geometry(&feature["geometry"], expected_family)?;
            entity(out, &name, FIRST_ENTITY + index, geom, scale, &mut total)?;
        }
        Ok(())
    })
}

fn write_document<W: Write, E: From<std::io::Error>>(
    out: &mut W,
    name: &str,
    code: u8,
    count: usize,
    mut entities: impl FnMut(&mut W) -> Result<(), E>,
) -> Result<(), E> {
    let add_layer = name != "0" && !name.eq_ignore_ascii_case("Defpoints");
    for line in TEMPLATE.lines() {
        match line {
            "@NEXT_HANDLE@" => writeln!(out, "{:X}", FIRST_ENTITY + count)?,
            "@UNITS@" => writeln!(out, "{code}")?,
            "@LAYER_COUNT@" => writeln!(out, "{}", if add_layer { 3 } else { 2 })?,
            "@LAYER_RECORD@" => {
                if add_layer {
                    writeln!(
                        out,
                        "  0\nLAYER\n  5\nFE\n330\n1\n100\nAcDbSymbolTableRecord"
                    )?;
                    writeln!(
                        out,
                        "100\nAcDbLayerTableRecord\n  2\n{name}\n 70\n0\n 62\n7\n  6\nContinuous"
                    )?;
                }
            }
            "@ENTITIES@" => entities(out)?,
            _ => writeln!(out, "{line}")?,
        }
    }
    Ok(())
}

/// Layer zero, native XY, optional left-aligned TEXT colocated with each point.
pub(crate) fn write_labeled_points(
    out: &mut impl Write,
    points: &[(f64, f64, &str)],
) -> std::io::Result<()> {
    let entities = points.len()
        + points
            .iter()
            .filter(|(_, _, label)| !label.is_empty())
            .count();
    write_document(out, "0", Unit::Meter.encoding().0, entities, |out| {
        let mut handle = FIRST_ENTITY;
        for &(x, y, label) in points {
            entity_header(out, "POINT", handle, "0", "AcDbPoint")?;
            writeln!(out, " 10\n{x}\n 20\n{y}\n 30\n0")?;
            handle += 1;
            if !label.is_empty() {
                entity_header(out, "TEXT", handle, "0", "AcDbText")?;
                let text = label.replace(['\r', '\n'], "");
                writeln!(
                    out,
                    " 10\n{x}\n 20\n{y}\n 30\n0\n 40\n2.5\n  1\n{}",
                    text.trim_end_matches('^')
                )?;
                writeln!(out, " 11\n{x}\n 21\n{y}\n 31\n0\n100\nAcDbText")?;
                handle += 1;
            }
        }
        Ok(())
    })
}

fn entity_header(
    out: &mut impl Write,
    kind: &str,
    handle: usize,
    layer: &str,
    subclass: &str,
) -> std::io::Result<()> {
    writeln!(
        out,
        "  0\n{kind}\n  5\n{handle:X}\n330\n17\n100\nAcDbEntity\n  8\n{layer}\n100\n{subclass}"
    )
}
fn geometry(raw: &Value, family: Option<&str>) -> Result<Geom, WorkerError> {
    let kind = raw["type"].as_str().unwrap_or("None");
    if raw.is_null() || raw.as_object().is_some_and(|o| o.is_empty()) {
        return Err(WorkerError::coded(
            "CAD_GEOMETRY_UNSUPPORTED",
            "DXF cannot preserve missing geometry",
        ));
    }
    if !matches!(kind, "Point" | "LineString" | "Polygon") {
        return Err(WorkerError::coded(
            "CAD_GEOMETRY_UNSUPPORTED",
            &format!("unsupported DXF geometry: {kind}"),
        ));
    }
    if family.is_some_and(|f| f != kind) {
        return Err(WorkerError::invalid(
            "Geometry disagrees with layer family.",
        ));
    }
    // Use the editing contract to report the precise reason for an invalid geometry.
    if let Ok(geom) = Geom::deserialize(raw) {
        let valid = match &geom {
            Geom::Point(_) => true,
            Geom::Line(p) => p.len() >= 2,
            Geom::Polygon(rings) => {
                !rings.is_empty() && rings.iter().all(|r| r.len() >= 4 && r.first() == r.last())
            }
        };
        if valid {
            return Ok(geom);
        }
    }
    match geometry_wkt(raw.as_object(), kind) {
        Err(EditError::Platform { code, message, .. }) => Err(WorkerError::coded(code, &message)),
        _ => Err(WorkerError::coded(
            "INVALID_GEOMETRY",
            "Invalid two-dimensional geometry.",
        )),
    }
}
fn entity(
    out: &mut impl Write,
    layer: &str,
    handle: usize,
    geom: Geom,
    scale: f64,
    total: &mut usize,
) -> Result<(), WorkerError> {
    let closed = matches!(geom, Geom::Polygon(_));
    let is_point = matches!(geom, Geom::Point(_));
    let count = geom.positions().count();
    *total += count;
    if count > 4096 || *total > 200_000 {
        return Err(WorkerError::coded(
            "CAD_CURVE_LIMIT",
            "DXF export position limit exceeded",
        ));
    }
    if geom
        .positions()
        .flatten()
        .any(|v| !v.is_finite() || v.abs() > 1e9)
    {
        return Err(WorkerError::coded(
            "CAD_COORDINATE_LIMIT",
            "invalid or unbounded CAD coordinate",
        ));
    }
    let points = match &geom {
        Geom::Point(p) => std::slice::from_ref(p),
        Geom::Line(p) => p.as_slice(),
        Geom::Polygon(r) if r.len() == 1 => r[0].as_slice(),
        Geom::Polygon(_) => {
            return Err(WorkerError::coded(
                "CAD_GEOMETRY_UNSUPPORTED",
                "DXF simple polylines cannot preserve polygon holes",
            ))
        }
    };
    let (kind, subclass) = if is_point {
        ("POINT", "AcDbPoint")
    } else {
        ("LWPOLYLINE", "AcDbPolyline")
    };
    entity_header(out, kind, handle, layer, subclass)?;
    if !is_point {
        writeln!(out, " 90\n{count}\n 70\n{}", u8::from(closed))?;
    }
    let mut xy = String::new();
    for &[x, y] in points {
        xy.clear();
        push_float(&mut xy, x * scale);
        xy.push_str("\n 20\n");
        push_float(&mut xy, y * scale);
        writeln!(out, " 10\n{xy}")?;
    }
    if is_point {
        writeln!(out, " 30\n0.0")?;
    }
    Ok(())
}
