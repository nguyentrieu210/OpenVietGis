//! Shared native CAD placement adapter. Geometry is owned by the existing
//! DXF decoder / editing contract; placement arithmetic is in ovg-core.
use crate::{
    cad_dxf::Unit,
    connectors::transfer_worker::WorkerError,
    transfers::codec::{push_canonical, Geom},
};
use ovg_core::cad_placement::{fit_web, CadUnit, Control, Placement, Point};
use ovg_storage::editing::domain::geometry_wkt;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) type Result<T> = std::result::Result<T, WorkerError>;

#[derive(Deserialize)]
pub(super) struct Request {
    pub crs_code: i32,
    pub units: CadUnit,
    pub controls: Vec<Control>,
    pub web_controls: Option<Vec<Control>>,
    pub tolerance_m: f64,
    pub max_scale_deviation: f64,
}
impl Request {
    pub(super) fn fit(&self, document_id: Uuid, version: i32) -> Result<Placement> {
        validate_document(document_id, version)?;
        fit_web(
            self.crs_code,
            self.units,
            &self.controls,
            self.web_controls.as_deref(),
            self.tolerance_m,
            self.max_scale_deviation,
        )
        .map_err(georef)
    }
}
#[derive(Deserialize)]
struct PlacementMeta {
    algorithm: String,
    units: CadUnit,
    crs_code: i32,
    controls: Vec<Control>,
    tolerance_grid_m: f64,
    max_scale_deviation: f64,
    native_reference: Option<Box<PlacementMeta>>,
}

pub(super) fn georef(message: &str) -> WorkerError {
    WorkerError::coded("CAD_GEOREFERENCE_INVALID", message)
}
fn validate_document(document_id: Uuid, version: i32) -> Result<()> {
    if document_id.is_nil() || !(1..=20).contains(&version) {
        return Err(georef("Unsupported explicit grid profile"));
    }
    Ok(())
}
pub(super) fn reviewed(summary: &Value, document_id: Uuid, version: i32) -> Result<Placement> {
    validate_document(document_id, version)?;
    let meta: PlacementMeta = serde_json::from_value(summary["placement"].clone())
        .map_err(|_| georef("Missing reviewed CAD placement"))?;
    if meta.algorithm != "similarity-grid-2d-v1" {
        return Err(georef("Missing reviewed CAD placement"));
    }
    let (crs, controls, web) = match &meta.native_reference {
        Some(native) => (
            native.crs_code,
            native.controls.as_slice(),
            Some(meta.controls.as_slice()),
        ),
        None => (meta.crs_code, meta.controls.as_slice(), None),
    };
    fit_web(
        crs,
        meta.units,
        controls,
        web,
        meta.tolerance_grid_m,
        meta.max_scale_deviation,
    )
    .map_err(georef)
}
pub(super) fn unit(value: CadUnit) -> Unit {
    match value {
        CadUnit::Meter => Unit::Meter,
        CadUnit::Centimeter => Unit::Centimeter,
        CadUnit::Millimeter => Unit::Millimeter,
    }
}

pub(super) fn transform(
    mut shape: Geom,
    mut f: impl FnMut(Point) -> Result<Point>,
) -> Result<Geom> {
    let mut point = |p: &mut Point| -> Result<()> {
        *p = f(*p)?;
        Ok(())
    };
    match &mut shape {
        Geom::Point(p) => point(p)?,
        Geom::Line(points) => {
            for p in points {
                point(p)?;
            }
        }
        Geom::Polygon(rings) => {
            for p in rings.iter_mut().flatten() {
                point(p)?;
            }
        }
    }
    validate(&shape)?;
    Ok(shape)
}

pub(super) fn validate(shape: &Geom) -> Result<()> {
    let geometry = serde_json::to_value(shape)?;
    geometry_wkt(geometry.as_object(), shape.family())
        .map_err(|_| WorkerError::coded("INVALID_GEOMETRY", "Invalid placed CAD geometry"))?;
    Ok(())
}

pub(super) fn extent(points: impl Iterator<Item = Point>) -> Result<Value> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in points {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    if !b.iter().all(|v| v.is_finite()) {
        return Err(georef("No placed geometry"));
    }
    Ok(json!({"min_x":b[0],"min_y":b[1],"max_x":b[2],"max_y":b[3]}))
}

// Preserve Python json.dumps default separators and placement metadata insertion
// order for existing inspection receipts. Existing canonical float/escape
// codec is reused; do not insert spaces inside a quoted string.
fn spaced_scalar(value: &Value) -> String {
    let mut compact = String::new();
    push_canonical(&mut compact, value);
    let mut out = String::new();
    let mut quoted = false;
    let mut escape = false;
    for c in compact.chars() {
        out.push(c);
        if quoted {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
        } else if c == ',' || c == ':' {
            out.push(' ');
        }
    }
    out
}

pub(super) fn ordered_metadata(meta: &Value) -> String {
    let keys = [
        "algorithm",
        "cad_document_id",
        "cad_document_version",
        "crs_code",
        "units",
        "controls",
        "origin_m",
        "translation",
        "scale",
        "rotation_radians",
        "tolerance_grid_m",
        "max_scale_deviation",
        "rmse_grid_m",
        "max_residual_grid_m",
        "residuals_grid_m",
        "survey_grade",
        "local_radius_grid_m",
        "native_reference",
        "reference_method",
    ];
    let mut out = String::from("{");
    let mut first = true;
    for k in keys {
        if let Some(v) = meta.get(k) {
            if !first {
                out.push_str(", ");
            }
            first = false;
            out.push_str(&format!("\"{k}\": "));
            if k == "native_reference" {
                out.push_str(&ordered_metadata(v));
            } else {
                out.push_str(&spaced_scalar(v));
            }
        }
    }
    out.push('}');
    out
}
