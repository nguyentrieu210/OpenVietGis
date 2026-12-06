//! Horn 3x3 terrain gradients, slope, downslope aspect and hillshade.
//! Metric north-up grid; border and incomplete neighbourhoods are NoData.
use crate::Grid;
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub azimuth_deg: f64,
    pub altitude_deg: f64,
    pub max_cells: usize,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug)]
pub struct Products {
    pub slope_deg: Vec<f32>,
    pub aspect_deg: Vec<f32>,
    pub hillshade: Vec<f32>,
    pub valid: u64,
}
pub fn calculate(
    g: Grid,
    z: &[f32],
    p: Policy,
    stop: impl FnMut() -> bool,
) -> Result<Products, Error> {
    calculate_rect(g, g.gsd, z, p, stop)
}
/// [`calculate`] for cells `g.gsd` metres wide (east-west) and `ns` metres tall.
pub fn calculate_rect(
    g: Grid,
    ns: f64,
    z: &[f32],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Products, Error> {
    if g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !ns.is_finite()
        || ns <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !p.azimuth_deg.is_finite()
        || !(0. ..360.).contains(&p.azimuth_deg)
        || !p.altitude_deg.is_finite()
        || !(0. ..=90.).contains(&p.altitude_deg)
        || z.iter().any(|v| v.is_infinite())
    {
        return Err(Error::Invalid);
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    if z.len() != n || n > p.max_cells || n > 16_000_000 || n as u64 * 12 > p.max_work_bytes {
        return Err(Error::Limit);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    let mut q = Products {
        slope_deg: vec![f32::NAN; n],
        aspect_deg: vec![f32::NAN; n],
        hillshade: vec![f32::NAN; n],
        valid: 0,
    };
    let az = p.azimuth_deg.to_radians();
    let el = p.altitude_deg.to_radians();
    let light = [el.cos() * az.sin(), el.cos() * az.cos(), el.sin()];
    for y in 1..h.saturating_sub(1) {
        if stop() {
            return Err(Error::Cancelled);
        }
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let Some(a) = window(z, i, w) else {
                continue;
            };
            let dx = (a[2] + 2. * a[5] + a[8] - a[0] - 2. * a[3] - a[6]) / (8. * g.gsd);
            let dy = (a[0] + 2. * a[1] + a[2] - a[6] - 2. * a[7] - a[8]) / (8. * ns);
            let gradient = dx.hypot(dy);
            if !gradient.is_finite() {
                return Err(Error::Invalid);
            }
            q.slope_deg[i] = gradient.atan().to_degrees() as f32;
            if gradient > 0. {
                q.aspect_deg[i] = (-dx).atan2(-dy).to_degrees().rem_euclid(360.) as f32;
            }
            let norm = gradient.hypot(1.);
            let shade =
                (-dx / norm * light[0] - dy / norm * light[1] + light[2] / norm).clamp(0., 1.);
            q.hillshade[i] = (255. * shade) as f32;
            q.valid += 1;
        }
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(q)
}
/// Row-major 3x3 neighbourhood of interior cell `i`; None when any cell is not finite.
fn window(z: &[f32], i: usize, w: usize) -> Option<[f64; 9]> {
    let a = [
        z[i - w - 1],
        z[i - w],
        z[i - w + 1],
        z[i - 1],
        z[i],
        z[i + 1],
        z[i + w - 1],
        z[i + w],
        z[i + w + 1],
    ];
    a.iter().all(|v| v.is_finite()).then(|| a.map(f64::from))
}
/// Standard (ArcGIS) total curvature in 1/100 z-units, `-200 (D + E)` with D and E the
/// east-west and north-south second differences. Positive is upwardly convex; edges are NaN.
pub fn curvature(g: Grid, ns: f64, z: &[f32]) -> Result<Vec<f32>, Error> {
    let (w, h) = (g.width as usize, g.height as usize);
    if w == 0
        || h == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !ns.is_finite()
        || ns <= 0.
        || z.iter().any(|v| v.is_infinite())
    {
        return Err(Error::Invalid);
    }
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    if z.len() != n || n > 16_000_000 {
        return Err(Error::Limit);
    }
    let mut out = vec![f32::NAN; n];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if let Some(a) = window(z, i, w) {
                let d = ((a[3] + a[5]) / 2. - a[4]) / (g.gsd * g.gsd);
                let e = ((a[1] + a[7]) / 2. - a[4]) / (ns * ns);
                out[i] = (-200. * (d + e)) as f32;
            }
        }
    }
    Ok(out)
}
/// Sample a polyline at evenly spaced chainages, including its end. Bilinear
/// sampling of cell centres requires finite samples with nonzero weights.
/// Coordinates and distances are in the input metric projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfilePoint {
    pub distance_m: f64,
    pub xy: [f64; 2],
    pub elevation_m: Option<f64>,
}
fn sample(g: Grid, z: &[f32], xy: [f64; 2]) -> Option<f64> {
    let x = (xy[0] - g.origin_x) / g.gsd - 0.5;
    let y = (g.origin_y - xy[1]) / g.gsd - 0.5;
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.
        || y < 0.
        || x > f64::from(g.width - 1)
        || y > f64::from(g.height - 1)
    {
        return None;
    }
    let (ix, iy) = (x.floor() as usize, y.floor() as usize);
    let w = g.width as usize;
    let (tx, ty) = (x - ix as f64, y - iy as f64);
    let mut value = 0.;
    for (xx, wx) in [(ix, 1. - tx), ((ix + 1).min(w - 1), tx)] {
        for (yy, wy) in [(iy, 1. - ty), ((iy + 1).min(g.height as usize - 1), ty)] {
            let weight = wx * wy;
            if weight == 0. {
                continue;
            }
            let h = z[yy * w + xx];
            if !h.is_finite() {
                return None;
            }
            value += weight * f64::from(h);
        }
    }
    Some(value)
}
pub fn profile(
    g: Grid,
    z: &[f32],
    line: &[[f64; 2]],
    step_m: f64,
    max_samples: usize,
    mut stop: impl FnMut() -> bool,
) -> Result<Vec<ProfilePoint>, Error> {
    if g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || u64::from(g.width) * u64::from(g.height) != z.len() as u64
        || z.len() > 16_000_000
        || line.len() < 2
        || line.len() > 100_000
        || !step_m.is_finite()
        || step_m <= 0.
        || !(2..=1_000_000).contains(&max_samples)
        || line.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(Error::Invalid);
    }
    let mut ends = Vec::with_capacity(line.len());
    ends.push(0.);
    let mut total = 0.;
    for p in line.windows(2) {
        let d = (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
        if !d.is_finite() || d <= 0. {
            return Err(Error::Invalid);
        }
        let next = total + d;
        if next <= total || !next.is_finite() {
            return Err(Error::Limit);
        }
        total = next;
        ends.push(total);
    }
    let intervals = (total / step_m).ceil();
    if !intervals.is_finite() || intervals >= max_samples as f64 {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(intervals as usize + 1);
    let mut seg = 0;
    for k in 0..=intervals as usize {
        if stop() {
            return Err(Error::Cancelled);
        }
        let d = if k == intervals as usize {
            total
        } else {
            (k as f64 * step_m).min(total)
        };
        while seg + 1 < ends.len() - 1 && ends[seg + 1] < d {
            seg += 1;
        }
        let t = (d - ends[seg]) / (ends[seg + 1] - ends[seg]);
        let xy = std::array::from_fn(|i| line[seg][i] + t * (line[seg + 1][i] - line[seg][i]));
        out.push(ProfilePoint {
            distance_m: d,
            xy,
            elevation_m: sample(g, z, xy),
        });
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn g() -> Grid {
        Grid {
            origin_x: 0.,
            origin_y: 3.,
            gsd: 1.,
            width: 3,
            height: 3,
        }
    }
    fn p() -> Policy {
        Policy {
            azimuth_deg: 270.,
            altitude_deg: 45.,
            max_cells: 9,
            max_work_bytes: 1024,
        }
    }
    #[test]
    fn east_rising_plane_and_flat() {
        let q = calculate(g(), &[0., 1., 2., 0., 1., 2., 0., 1., 2.], p(), || false).unwrap();
        assert_eq!(q.slope_deg[4], 45.);
        assert_eq!(q.aspect_deg[4], 270.);
        assert!((q.hillshade[4] - 255.).abs() < 1e-4);
        assert_eq!(q.valid, 1);
        let q = calculate(g(), &[5.; 9], p(), || false).unwrap();
        assert!(q.aspect_deg[4].is_nan());
        assert_eq!(q.slope_deg[4], 0.);
    }
    #[test]
    fn rectangular_cells_and_curvature() {
        // Rows are 2 m apart and rise 1 m to the north: 0.5 gradient facing south.
        let z = [2., 2., 2., 1., 1., 1., 0., 0., 0.];
        let q = calculate_rect(g(), 2., &z, p(), || false).unwrap();
        assert_eq!(q.slope_deg[4], 0.5f64.atan().to_degrees() as f32);
        assert_eq!(q.aspect_deg[4], 180.);
        let bowl = [2., 1., 2., 1., 0., 1., 2., 1., 2.];
        let c = curvature(g(), 1., &bowl).unwrap();
        assert_eq!(c[4], -400.);
        assert!(c[0].is_nan());
        assert_eq!(curvature(g(), 2., &bowl).unwrap()[4], -250.);
        assert_eq!(curvature(g(), 1., &[3.; 9]).unwrap()[4], 0.);
        assert!(matches!(curvature(g(), 0., &bowl), Err(Error::Invalid)));
    }
    #[test]
    fn strict_nodata() {
        let mut z = [1.; 9];
        z[0] = f32::NAN;
        assert_eq!(calculate(g(), &z, p(), || false).unwrap().valid, 0);
    }
    #[test]
    fn profile_chainage_and_nodata() {
        let z = [0., 1., 2., 0., 1., 2., 0., 1., 2.];
        let q = profile(g(), &z, &[[0.5, 1.5], [2.5, 1.5]], 0.75, 10, || false).unwrap();
        assert_eq!(q.len(), 4);
        assert_eq!(q[1].elevation_m, Some(0.75));
        assert_eq!(q[3].distance_m, 2.);
        let mut z = z;
        z[4] = f32::NAN;
        let q = profile(g(), &z, &[[0.5, 1.5], [2.5, 1.5]], 1., 10, || false).unwrap();
        assert_eq!(q[1].elevation_m, None);
    }
}
