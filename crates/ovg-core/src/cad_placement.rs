//! Bounded R048 similarity placement. No HTTP, filesystem or inferred datum transform.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

pub type Point = [f64; 2];
pub type Control = [Point; 2];
const GRID: f64 = crate::crs::WEB_MERCATOR_MAX_COORDINATE_METRE;
const RADIUS: f64 = 10_000.0;
const EARTH: f64 = 6_378_137.0;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CadUnit {
    Meter,
    Centimeter,
    Millimeter,
}
impl CadUnit {
    pub fn metres(self) -> f64 {
        match self {
            Self::Meter => 1.,
            Self::Centimeter => 0.01,
            Self::Millimeter => 0.001,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Placement {
    crs: i32,
    origin: Point,
    translation: Point,
    scale: f64,
    rotation: f64,
    unit: CadUnit,
    controls: Vec<Control>,
    tolerance: f64,
    deviation: f64,
    residuals: Vec<f64>,
    radius: Option<f64>,
    native: Option<Box<Placement>>,
}

pub type Result<T> = std::result::Result<T, &'static str>;

fn valid(p: Point, limit: f64) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= limit)
}
fn grid(p: Point, crs: i32) -> bool {
    match crs {
        3857 => valid(p, GRID),
        5899 => {
            valid(p, 1e9)
                && (100000. ..=900000.).contains(&p[0])
                && (0. ..=3000000.).contains(&p[1])
        }
        _ => false,
    }
}
fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Placement {
    fn project(&self, p: Point) -> Result<Point> {
        if !valid(p, 1e9) {
            return Err("CAD coordinate outside bounded input");
        }
        let x = (p[0] - self.origin[0]) * self.scale;
        let y = (p[1] - self.origin[1]) * self.scale;
        let c = self.rotation.cos();
        let s = self.rotation.sin();
        let q = [
            self.translation[0] + c * x - s * y,
            self.translation[1] + s * x + c * y,
        ];
        if !grid(q, self.crs) {
            return Err("Placed geometry outside declared grid bounds");
        }
        if self
            .radius
            .is_some_and(|r| distance(q, self.translation) > r)
        {
            return Err("Local VN-2000 placement exceeds supported control-centre radius");
        }
        Ok(q)
    }

    /// Inverse of the independently reviewed web placement; result is local metres.
    pub fn local_point(&self, p: Point) -> Result<Point> {
        if !grid(p, self.crs) {
            return Err("GIS coordinate outside declared grid bounds");
        }
        if self
            .radius
            .is_some_and(|r| distance(p, self.translation) > r)
        {
            return Err("Local VN-2000 placement exceeds supported control-centre radius");
        }
        if !self.scale.is_finite() || self.scale <= 0. {
            return Err("Invalid placement scale");
        }
        let x = p[0] - self.translation[0];
        let y = p[1] - self.translation[1];
        let c = self.rotation.cos();
        let s = self.rotation.sin();
        let q = [
            self.origin[0] + (c * x + s * y) / self.scale,
            self.origin[1] + (-s * x + c * y) / self.scale,
        ];
        if !valid(q, 1e9) {
            return Err("Inverse CAD coordinate outside bounded input");
        }
        if distance(self.project(q)?, p) > self.tolerance {
            return Err("Inverse placement exceeds declared numeric tolerance");
        }
        if let Some(native) = &self.native {
            native.project(q)?;
        }
        Ok(q)
    }

    /// Initial receipt-compatible numerical profile. For a unit-scale
    /// orthogonal control fit on an integer-metre grid, the legacy receipt
    /// representation has been qualified. General rotations/scale/noisy
    /// controls still require independent compatibility qualification.
    pub fn receipt_compatible_profile(&self) -> bool {
        let u = self.unit.metres();
        let integer = |p: Point| p.iter().all(|v| v.is_finite() && v.fract() == 0.0);
        let Some([d0, p0]) = self.controls.first() else {
            return false;
        };
        let d0 = [d0[0] * u, d0[1] * u];
        if self
            .controls
            .iter()
            .any(|[d, p]| !integer([d[0] * u, d[1] * u]) || !integer(*p))
        {
            return false;
        }
        let orthogonal = (0..4).any(|turn| {
            self.controls.iter().all(|[d, p]| {
                let x = d[0] * u - d0[0];
                let y = d[1] * u - d0[1];
                let q = match turn {
                    0 => [x, y],
                    1 => [-y, x],
                    2 => [-x, -y],
                    _ => [y, -x],
                };
                [p[0] - p0[0], p[1] - p0[1]] == q
            })
        });
        orthogonal
            && self
                .native
                .as_ref()
                .is_none_or(|n| n.receipt_compatible_profile())
    }

    pub fn tolerance(&self) -> f64 {
        self.tolerance
    }

    pub fn unit(&self) -> CadUnit {
        self.unit
    }

    pub fn native_point(&self, p: Point) -> Result<Option<Point>> {
        self.native.as_ref().map(|n| n.project(p)).transpose()
    }

    pub fn metadata(&self, document_id: Uuid, version: i32) -> Value {
        let max = self.residuals.iter().copied().fold(0., f64::max);
        let rmse = (self.residuals.iter().map(|x| x * x).sum::<f64>()
            / self.residuals.len() as f64)
            .sqrt();
        let mut value = json!({
            "algorithm":"similarity-grid-2d-v1",
            "cad_document_id":document_id,
            "cad_document_version":version,
            "crs_code":self.crs,
            "units":self.unit,
            "controls":self.controls,
            "origin_m":self.origin,
            "translation":self.translation,
            "scale":self.scale,
            "rotation_radians":self.rotation,
            "tolerance_grid_m":self.tolerance,
            "max_scale_deviation":self.deviation,
            "rmse_grid_m":rmse,
            "max_residual_grid_m":max,
            "residuals_grid_m":self.residuals,
            "survey_grade":false,
        });
        if let Some(radius) = self.radius {
            value["local_radius_grid_m"] = json!(radius);
        }
        if let Some(native) = &self.native {
            value["native_reference"] = native.metadata(document_id, version);
            value["reference_method"] = json!("independent-paired-control-fits");
        }
        value
    }

    /// CAD coordinates are already scaled to local metres by the DXF codec.
    pub fn web_point(&self, p: Point) -> Result<Point> {
        if let Some(native) = &self.native {
            native.project(p)?;
        }
        self.project(p)
    }
}

fn fit(
    crs: i32,
    unit: CadUnit,
    controls: &[Control],
    tolerance: f64,
    deviation: f64,
) -> Result<Placement> {
    if !matches!(crs, 3857 | 5899) {
        return Err("Unsupported explicit grid profile");
    }
    if !(3..=100).contains(&controls.len())
        || controls
            .iter()
            .any(|[d, p]| !valid(*d, 1e9) || !grid(*p, crs))
    {
        return Err("3–100 finite control point pairs required");
    }
    if !(1e-6..=1000.).contains(&tolerance) {
        return Err("Control residual tolerance must be between 0.000001 and 1000 grid metres");
    }
    if !(0. ..=0.2).contains(&deviation) {
        return Err("Scale deviation must be between 0 and 0.2");
    }
    let u = unit.metres();
    let n = controls.len() as f64;
    let origin = [
        controls.iter().map(|[d, _]| d[0] * u).sum::<f64>() / n,
        controls.iter().map(|[d, _]| d[1] * u).sum::<f64>() / n,
    ];
    let translation = [
        controls.iter().map(|[_, p]| p[0]).sum::<f64>() / n,
        controls.iter().map(|[_, p]| p[1]).sum::<f64>() / n,
    ];
    let (mut xx, mut yy, mut xy, mut a, mut b) = (0., 0., 0., 0., 0.);
    for [d, p] in controls {
        let x = d[0] * u - origin[0];
        let y = d[1] * u - origin[1];
        let dx = p[0] - translation[0];
        let dy = p[1] - translation[1];
        xx += x * x;
        yy += y * y;
        xy += x * y;
        a += x * dx + y * dy;
        b += x * dy - y * dx;
    }
    let norm = xx + yy;
    if norm < 1e-12 || xx * yy - xy * xy <= 1e-10 * norm * norm {
        return Err("Control points are collinear or degenerate");
    }
    let scale = a.hypot(b) / norm;
    if !scale.is_finite() || scale <= 0. || (scale - 1.).abs() > deviation + 1e-9 {
        return Err("Scale is inconsistent with declared drawing units");
    }
    let mut placement = Placement {
        crs,
        origin,
        translation,
        scale,
        rotation: b.atan2(a),
        unit,
        controls: controls.to_vec(),
        tolerance,
        deviation,
        residuals: Vec::with_capacity(controls.len()),
        radius: None,
        native: None,
    };
    for [d, p] in controls {
        let residual = distance(placement.project([d[0] * u, d[1] * u])?, *p);
        if residual > tolerance {
            return Err("Control point residual exceeds tolerance");
        }
        placement.residuals.push(residual);
    }
    Ok(placement)
}

pub fn fit_web(
    crs: i32,
    unit: CadUnit,
    controls: &[Control],
    web_controls: Option<&[Control]>,
    tolerance: f64,
    deviation: f64,
) -> Result<Placement> {
    let mut base = fit(crs, unit, controls, tolerance, deviation)?;
    if crs == 3857 {
        if web_controls.is_some() {
            return Err("Redundant web controls for EPSG:3857");
        }
        return Ok(base);
    }
    let web = web_controls
        .filter(|v| v.len() == controls.len() && v.iter().zip(controls).all(|(a, b)| a[0] == b[0]))
        .ok_or("VN-2000 requires matching surveyed/reference web control pairs")?;
    let mut placement = fit(3857, unit, web, tolerance, deviation)?;
    for ([_, p], [_, w]) in controls.iter().zip(web) {
        let lat = (w[1] / EARTH).sinh().atan();
        let lon = w[0] / EARTH;
        let e = 500000. + EARTH * (lon - 107.75f64.to_radians()) * lat.cos();
        let n = EARTH * lat;
        if (e - p[0]).abs() > 150000. || (n - p[1]).abs() > 150000. {
            return Err("VN-2000 and web control positions are grossly inconsistent");
        }
        if distance(*p, base.translation) > RADIUS || distance(*w, placement.translation) > RADIUS {
            return Err("Local VN-2000 control span exceeds the 10 km radius");
        }
    }
    base.radius = Some(RADIUS);
    placement.radius = Some(RADIUS);
    placement.native = Some(Box::new(base));
    Ok(placement)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translation_rotation_units_and_invalid_controls() {
        let controls = [
            [[0., 0.], [100., 200.]],
            [[1000., 0.], [100., 201.]],
            [[0., 1000.], [99., 200.]],
        ];
        let fit = fit_web(3857, CadUnit::Millimeter, &controls, None, 1e-6, 0.01).unwrap();
        let p = fit.web_point([0.5, 0.5]).unwrap();
        assert!(distance(p, [99.5, 200.5]) < 1e-10);
        assert!(distance(fit.local_point(p).unwrap(), [0.5, 0.5]) < 1e-10);
        assert!(fit.local_point([GRID + 1., 0.]).is_err());
        let meta = fit.metadata(Uuid::from_u128(1), 1);
        assert_eq!(meta["units"], "millimeter");
        assert_eq!(meta["residuals_grid_m"].as_array().unwrap().len(), 3);
        assert!(fit_web(3857, CadUnit::Meter, &controls, None, 1e-6, 0.01).is_err());
        assert!(fit_web(
            3857,
            CadUnit::Millimeter,
            &controls,
            Some(&controls),
            1e-6,
            0.01
        )
        .is_err());
        let bad = [
            [[0., 0.], [0., 0.]],
            [[1., 0.], [1., 0.]],
            [[2., 0.], [2., 0.]],
        ];
        assert!(fit_web(3857, CadUnit::Meter, &bad, None, 1e-6, 0.01).is_err());
        assert!(fit.web_point([f64::NAN, 0.]).is_err());
    }
}
