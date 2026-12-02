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
    py_hypot(a[0] - b[0], a[1] - b[1])
}

/// CPython >= 3.12 `sum()` of floats: Neumaier compensated summation. The
/// placement receipt hashes the reference's float results, so the kernel
/// must reproduce them bit for bit (naive summation drifts on non-integer
/// or rotated control grids).
fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut c) = (0.0f64, 0.0f64);
    for x in values {
        let t = total + x;
        c += if total.abs() >= x.abs() {
            (total - t) + x
        } else {
            (x - t) + total
        };
        total = t;
    }
    if c != 0.0 && c.is_finite() {
        total += c;
    }
    total
}

/// CPython `math.hypot(x, y)` / `math.dist` (`vector_norm`): power-of-two
/// scaling, exact squares and sums as double-length values, then one
/// differential correction. Differs from libm `hypot` in the last bit.
fn py_hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let max = x.max(y);
    if max == 0.0 {
        return max;
    }
    // frexp: max = m * 2^e with m in [0.5, 1).
    let bits = max.to_bits();
    let raw_exp = ((bits >> 52) & 0x7ff) as i32;
    let e = if raw_exp != 0 {
        raw_exp - 1022
    } else {
        let mantissa = bits & ((1u64 << 52) - 1);
        (63 - mantissa.leading_zeros() as i32) - 1073
    };
    if e < -1023 {
        // As CPython: rescale tiny inputs by DBL_MIN and recurse.
        return f64::MIN_POSITIVE * py_hypot(x / f64::MIN_POSITIVE, y / f64::MIN_POSITIVE);
    }
    // scale = 2^-e exactly (2^-1024 is the only subnormal case).
    let scale = if 1023 - e >= 1 {
        f64::from_bits(((1023 - e) as u64) << 52)
    } else {
        f64::from_bits(1u64 << 51)
    };
    // dl_mul (exact square via FMA) and dl_fast_sum (|csum| >= |hi|).
    let (mut csum, mut frac1, mut frac2) = (1.0f64, 0.0f64, 0.0f64);
    for v in [x * scale, y * scale] {
        let hi = v * v;
        let lo = v.mul_add(v, -hi);
        let sum = csum + hi;
        frac2 += hi - (sum - csum);
        frac1 += lo;
        csum = sum;
    }
    let mut h = (csum - 1.0 + (frac1 + frac2)).sqrt();
    let hi = -h * h;
    let lo = (-h).mul_add(h, -hi);
    let sum = csum + hi;
    frac2 += hi - (sum - csum);
    frac1 += lo;
    csum = sum;
    h += (csum - 1.0 + (frac1 + frac2)) / (2.0 * h);
    h / scale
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
        let rmse =
            (py_sum(self.residuals.iter().map(|x| x * x)) / self.residuals.len() as f64).sqrt();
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
        py_sum(controls.iter().map(|[d, _]| d[0] * u)) / n,
        py_sum(controls.iter().map(|[d, _]| d[1] * u)) / n,
    ];
    let translation = [
        py_sum(controls.iter().map(|[_, p]| p[0])) / n,
        py_sum(controls.iter().map(|[_, p]| p[1])) / n,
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
    let scale = py_hypot(a, b) / norm;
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
    /// Bit-exact against CPython 3.13.18 `math.hypot` and `sum()`; the hypot
    /// inputs were chosen where CPython differs from `sqrt(x*x + y*y)` and the
    /// sums where it differs from naive left-to-right addition.
    #[test]
    fn cpython_hypot_and_sum_are_bit_exact() {
        let f = f64::from_bits;
        let hypot: [(u64, u64, u64); 17] = [
            (
                13752079323855698335,
                13793779236989232809,
                4570407211751637623,
            ),
            (
                13753793658862302638,
                13777538495097138541,
                4554168170097320089,
            ),
            (
                4587385678176994298,
                13813641905471907938,
                4591333055226726030,
            ),
            (
                4675218688943466590,
                13850325788870964173,
                4675218689880578472,
            ),
            (
                13760762246239671576,
                4571859057457810079,
                4571859124566225230,
            ),
            (
                4637927240680027044,
                13752602700792198608,
                4637927240680027057,
            ),
            (
                13902449598367973080,
                13904361785132775493,
                4682395498727251346,
            ),
            (
                4576502742737863117,
                4590473838099713568,
                4590512190371490974,
            ),
            (
                13821441661884973912,
                13706828322065991166,
                4598069625030198106,
            ),
            (
                13726760400749872789,
                4486818385591732241,
                4503417546291758908,
            ),
            (
                13936694877584878107,
                13835345391895810176,
                4713322840730102391,
            ),
            (
                4681266282169864660,
                13821832618481865036,
                4681266282169890215,
            ),
            (0, 0, 0),
            (
                4613937818241073152,
                4616189618054758400,
                4617315517961601024,
            ),
            (1, 0, 1),
            (20240225330731, 60720675992193, 64005212400145),
            (13836183955189006336, 0, 4612811918334230528),
        ];
        for (x, y, expected) in hypot {
            assert_eq!(
                py_hypot(f(x), f(y)).to_bits(),
                expected,
                "hypot({}, {})",
                f(x),
                f(y)
            );
        }
        let sums: [(&[u64], u64); 8] = [
            (
                &[
                    4704041189831114233,
                    13890060028544971783,
                    4680605768356867135,
                    4647977420058114032,
                    4627686172998552146,
                ],
                4704204486743963467,
            ),
            (
                &[
                    4704264211215339530,
                    4680797814855161551,
                    4636111982262890427,
                ],
                4704453825682178605,
            ),
            (
                &[
                    13858370117214304362,
                    13882352558816579035,
                    4635535597338805238,
                    13824513692857695640,
                    4600375173267067748,
                    13858249390021185579,
                ],
                13882497634232936851,
            ),
            (
                &[
                    13898580797386090512,
                    13871128678622165975,
                    13861091429626250321,
                    4709606937828967841,
                    4688507630283402159,
                    4665575597698512329,
                ],
                4709873783212785316,
            ),
            (
                &[
                    13934202857170108078,
                    4665895762509140829,
                    13852383183310074648,
                    13875239825602821920,
                    13844294713119708393,
                    4680764820492864522,
                ],
                13934151748280899939,
            ),
            (
                &[
                    13825823025384506176,
                    13896399912106476565,
                    4628411601203021084,
                ],
                13896392508585103193,
            ),
            (
                &[
                    13928866438610829454,
                    4670452422313421734,
                    4641196097922967548,
                    4709232470182309974,
                    13851778051061447098,
                    4601289426902372944,
                ],
                4704000608246042941,
            ),
            (
                &[
                    4601259934066124132,
                    4626316742791405434,
                    13851877154480291454,
                    4589710314511265280,
                    13827571548072424902,
                ],
                13844011479352010938,
            ),
        ];
        for (values, expected) in sums {
            assert_eq!(py_sum(values.iter().map(|&b| f(b))).to_bits(), expected);
        }
    }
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
