//! Metric survey conversion for VN-2000, reusing the existing native projection
//! registry. An explicit, independently qualified 3D datum operation is required;
//! the 2D R003 reference transformation is NOT a survey accuracy authorization.
use super::{gnss, gnss_ppk, vertical_grid};
use ovg_spatial::{transform::project_native_vn2000, Coord2D};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Outside,
    Datum,
    Grid,
    Check,
    Limit,
}
#[derive(Debug, Clone, Copy)]
pub struct Geographic {
    pub lon: f64,
    pub lat: f64,
    pub ellipsoid_height: f64,
}
/// Trusted operation implementation returns VN-2000 geographic lon/lat/height
/// from source ECEF. It must bind the actual realization, epoch and resource
/// hashes; no automatic WGS84 ensemble or unqualified 2D fallback.
pub trait Datum3d {
    fn identity(&self) -> &str;
    fn to_vn2000(&self, ecef: [f64; 3], time_ns: i64) -> Result<Geographic, Error>;
}
#[derive(Debug, Clone, Copy)]
pub struct Check<'a> {
    pub id: &'a str,
    pub source_ecef: [f64; 3],
    pub time_ns: i64,
    pub expected: [f64; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub epsg: u32,
    pub bounds: [f64; 4],
    pub first_ns: i64,
    pub last_ns: i64,
    pub max_xy_rmse: f64,
    pub max_z_rmse: f64,
    pub max_3d: f64,
    pub datum_sigma_m: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub count: usize,
    pub xy_rmse: f64,
    pub z_rmse: f64,
    pub max_3d: f64,
}
pub struct Qualified<'a, D> {
    datum: &'a D,
    grid: vertical_grid::Grid<'a>,
    policy: Policy,
    pub report: Report,
    pub identity: String,
}
fn zone(code: u32) -> bool {
    ovg_core::crs::NATIVE_VN2000_ZONES
        .iter()
        .any(|z| z.code == code)
}
/// Same-datum mathematical conversion only. Coordinates are easting,northing.
pub fn project(epsg: u32, g: Geographic) -> Result<[f64; 3], Error> {
    if !zone(epsg) || !g.ellipsoid_height.is_finite() {
        return Err(Error::Invalid);
    }
    let p = project_native_vn2000(4756, epsg, Coord2D::new(g.lon, g.lat))
        .map_err(|_| Error::Outside)?;
    if !p.x.is_finite() || !p.y.is_finite() {
        return Err(Error::Invalid);
    }
    Ok([p.x, p.y, g.ellipsoid_height])
}
fn grid_hash(g: vertical_grid::Grid<'_>) -> Result<String, Error> {
    let n = u64::from(g.width) * u64::from(g.height);
    if n > 100_000_000 || g.separation.len() as u64 != n || g.width < 2 || g.height < 2 {
        return Err(Error::Limit);
    }
    let mut h = Sha256::new();
    h.update(b"ovg-vertical-grid-v1\0");
    for v in [g.west, g.south, g.dx, g.dy, g.sigma_m] {
        h.update(v.to_le_bytes());
    }
    h.update(g.width.to_le_bytes());
    h.update(g.height.to_le_bytes());
    for v in g.separation {
        h.update(v.to_le_bytes());
    }
    Ok(format!("{:x}", h.finalize()))
}
fn convert<D: Datum3d>(
    d: &D,
    g: vertical_grid::Grid<'_>,
    p: Policy,
    ecef: [f64; 3],
    time_ns: i64,
) -> Result<[f64; 3], Error> {
    let radius = ecef[0].hypot(ecef[1]).hypot(ecef[2]);
    if !ecef.iter().all(|v| v.is_finite())
        || !(6_000_000. ..=7_000_000.).contains(&radius)
        || time_ns < p.first_ns
        || time_ns > p.last_ns
    {
        return Err(Error::Outside);
    }
    let llh = d.to_vn2000(ecef, time_ns)?;
    let [w, s, e, n] = p.bounds;
    if !llh.lon.is_finite()
        || !llh.lat.is_finite()
        || llh.lon < w
        || llh.lon > e
        || llh.lat < s
        || llh.lat > n
    {
        return Err(Error::Outside);
    }
    let mut xyz = project(p.epsg, llh)?;
    xyz[2] = g
        .from_ellipsoid(llh.lon, llh.lat, llh.ellipsoid_height, 0.)
        .map_err(|_| Error::Grid)?
        .0;
    Ok(xyz)
}
impl<'a, D: Datum3d> Qualified<'a, D> {
    /// Caller supplies independently surveyed, unused control targets and
    /// authenticated datum/grid approval. Check samples do not estimate parameters.
    pub fn qualify(
        datum: &'a D,
        grid: vertical_grid::Grid<'a>,
        expected_grid: &str,
        p: Policy,
        checks: &[Check<'_>],
    ) -> Result<Self, Error> {
        if !super::digest(datum.identity())
            || !super::digest(expected_grid)
            || !zone(p.epsg)
            || checks.len() < 3
            || checks.len() > 512
            || p.first_ns >= p.last_ns
            || !p.bounds.iter().all(|v| v.is_finite())
            || p.bounds[0] >= p.bounds[2]
            || p.bounds[1] >= p.bounds[3]
            || ![p.max_xy_rmse, p.max_z_rmse, p.max_3d, p.datum_sigma_m]
                .iter()
                .all(|v| v.is_finite() && *v > 0.)
        {
            return Err(Error::Invalid);
        }
        if grid_hash(grid)? != expected_grid {
            return Err(Error::Grid);
        }
        // Require entire declared geographic rectangle to be covered by grid bounds.
        for lon in [p.bounds[0], p.bounds[2]] {
            for lat in [p.bounds[1], p.bounds[3]] {
                grid.interpolate(lon, lat).map_err(|_| Error::Grid)?;
            }
        }
        let mut ids = BTreeSet::new();
        let mut source = BTreeSet::new();
        let mut xy = 0.;
        let mut z = 0.;
        let mut max_3d = 0f64;
        let mut xy_positions = Vec::new();
        for c in checks {
            if !super::valid_id(c.id)
                || !ids.insert(c.id)
                || !c.expected.iter().all(|v| v.is_finite())
                || !source.insert(c.source_ecef.map(f64::to_bits))
            {
                return Err(Error::Invalid);
            }
            let q = convert(datum, grid, p, c.source_ecef, c.time_ns)?;
            let h = (q[0] - c.expected[0]).hypot(q[1] - c.expected[1]);
            let v = (q[2] - c.expected[2]).abs();
            xy += h * h;
            z += v * v;
            max_3d = max_3d.max(h.hypot(v));
            xy_positions.push([q[0], q[1]]);
        }
        // Reject coincident/collinear check layout (relative covariance determinant).
        let n = checks.len() as f64;
        let mean: [f64; 2] = std::array::from_fn(|i| xy_positions.iter().map(|v| v[i] / n).sum());
        let (mut xx, mut yy, mut cross) = (0., 0., 0.);
        for q in xy_positions {
            let x = q[0] - mean[0];
            let y = q[1] - mean[1];
            xx += x * x;
            yy += y * y;
            cross += x * y;
        }
        let t = xx + yy;
        if !t.is_finite() || t <= 1e-6 || (xx / t) * (yy / t) - (cross / t).powi(2) < 1e-8 {
            return Err(Error::Check);
        }
        let report = Report {
            count: checks.len(),
            xy_rmse: (xy / n).sqrt(),
            z_rmse: (z / n).sqrt(),
            max_3d,
        };
        if !report.xy_rmse.is_finite()
            || !report.z_rmse.is_finite()
            || report.xy_rmse > p.max_xy_rmse
            || report.z_rmse > p.max_z_rmse
            || max_3d > p.max_3d
        {
            return Err(Error::Check);
        }
        let mut h = Sha256::new();
        h.update(b"ovg-survey-crs-v1\0");
        h.update(datum.identity().as_bytes());
        h.update(expected_grid.as_bytes());
        h.update(p.epsg.to_le_bytes());
        h.update(p.first_ns.to_le_bytes());
        h.update(p.last_ns.to_le_bytes());
        for v in
            p.bounds
                .into_iter()
                .chain([p.max_xy_rmse, p.max_z_rmse, p.max_3d, p.datum_sigma_m])
        {
            h.update(v.to_le_bytes());
        }
        for c in checks {
            h.update((c.id.len() as u32).to_le_bytes());
            h.update(c.id.as_bytes());
            h.update(c.time_ns.to_le_bytes());
            for v in c.source_ecef.into_iter().chain(c.expected) {
                h.update(v.to_le_bytes());
            }
        }
        Ok(Self {
            datum,
            grid,
            policy: p,
            report,
            identity: format!("{:x}", h.finalize()),
        })
    }
    pub fn point(&self, ecef: [f64; 3], time_ns: i64) -> Result<[f64; 3], Error> {
        convert(self.datum, self.grid, self.policy, ecef, time_ns)
    }
    /// Central-difference ECEF covariance propagation through the same qualified
    /// 3D operation and grid. Refuse edge cases instead of extrapolating.
    pub fn camera_fix(
        &self,
        e: gnss_ppk::Epoch,
        lever: [f64; 3],
        lever_sigma: [f64; 3],
    ) -> Result<gnss::Fix, Error> {
        let antenna = self.point(e.ecef, e.time_ns)?;
        let mut j = [[0.; 3]; 3];
        for k in 0..3 {
            let mut a = e.ecef;
            let mut b = e.ecef;
            a[k] += 0.05;
            b[k] -= 0.05;
            let lo = self.point(b, e.time_ns)?;
            let hi = self.point(a, e.time_ns)?;
            for i in 0..3 {
                j[i][k] = (hi[i] - lo[i]) / 0.1;
            }
        }
        if lever_sigma.iter().any(|v| !v.is_finite() || *v < 0.) {
            return Err(Error::Invalid);
        }
        let sigma = std::array::from_fn(|i| {
            lever_sigma[i] + self.policy.datum_sigma_m + if i == 2 { self.grid.sigma_m } else { 0. }
        });
        gnss_ppk::camera_fix(e, antenna, j, lever, sigma).map_err(|_| Error::Invalid)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_zone_matches_existing_core_fixture() {
        let q = project(
            5899,
            Geographic {
                lon: 107.595,
                lat: 15.12,
                ellipsoid_height: 12.,
            },
        )
        .unwrap();
        assert!((q[0] - 483340.655837).abs() < 0.01);
        assert!((q[1] - 1672106.153998).abs() < 0.01);
        assert_eq!(q[2], 12.);
        assert!(project(
            4326,
            Geographic {
                lon: 107.595,
                lat: 15.12,
                ellipsoid_height: 12.
            }
        )
        .is_err());
    }
}
