//! Ground classification of an existing point cloud (LAS/LAZ/COPC).
//! Pass 1: per-cell lower envelope (surface.rs) opened by PMF (pmf.rs); the
//! surviving cells are the DTM. Pass 2: each point is labelled against it.
//! Memory is bounded by the grid, never by the point count. No interpolation:
//! cells without support stay nodata and their points are not called ground.
use super::{ortho::Grid, pmf, surface};

pub const GROUND: u8 = 2;
pub const UNCLASSIFIED: u8 = 1;
/// ASPRS low (7) and high (18) noise never shape the envelope and keep their class.
pub fn noise(class: u8) -> bool {
    class == 7 || class == 18
}
/// Metric projected CRS accepted for gridding: WGS84 UTM and native VN-2000 zones.
pub fn metric_crs(epsg: u32) -> bool {
    (32601..=32660).contains(&epsg)
        || (32701..=32760).contains(&epsg)
        || ovg_core::crs::NATIVE_VN2000_ZONES
            .iter()
            .any(|z| z.code == epsg)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    NoGround,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub gsd: f64,
    pub tolerance_m: f64,
    pub max_cells: usize,
    pub max_points: u64,
    pub pmf: pmf::Policy,
}
#[derive(Debug)]
pub struct Ground {
    pub grid: Grid,
    /// Accepted lower envelope (metres); NaN where rejected or unsupported.
    pub dtm: Vec<f32>,
    pub accepted: u64,
    pub rejected: u64,
    pub unsupported: u64,
    tolerance: f64,
}
/// `points` yields XYZ of the non-noise points; `min`/`max` bound their XY.
pub fn analyse(
    points: impl IntoIterator<Item = [f64; 3]>,
    min: [f64; 2],
    max: [f64; 2],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Ground, Error> {
    if !p.gsd.is_finite()
        || p.gsd <= 0.
        || !p.tolerance_m.is_finite()
        || p.tolerance_m <= 0.
        || p.tolerance_m > 10.
        || !min.iter().chain(&max).all(|v| v.is_finite())
        || max[0] < min[0]
        || max[1] < min[1]
    {
        return Err(Error::Invalid);
    }
    let cols = ((max[0] - min[0]) / p.gsd).floor() + 1.;
    let rows = ((max[1] - min[1]) / p.gsd).floor() + 1.;
    if cols * rows > p.max_cells as f64 {
        return Err(Error::Limit);
    }
    let grid = Grid {
        origin_x: min[0],
        origin_y: max[1],
        gsd: p.gsd,
        width: cols as u32,
        height: rows as u32,
    };
    let samples = points
        .into_iter()
        .take_while(|_| !stop())
        .map(|xyz| surface::Sample {
            xyz,
            class: surface::Class::Ground,
        });
    let lower = surface::rasterize(
        grid,
        samples,
        surface::Product::Dtm,
        p.max_cells,
        p.max_points,
        1,
    )
    .map_err(|e| match e {
        surface::Error::Invalid => Error::Invalid,
        surface::Error::Limit => Error::Limit,
    })?;
    if stop() {
        return Err(Error::Cancelled);
    }
    let r = pmf::filter(grid, &lower.elevations, p.pmf, &mut stop).map_err(|e| match e {
        pmf::Error::Invalid => Error::Invalid,
        pmf::Error::Limit => Error::Limit,
        pmf::Error::Cancelled => Error::Cancelled,
    })?;
    if r.accepted == 0 {
        return Err(Error::NoGround);
    }
    Ok(Ground {
        grid,
        dtm: r.elevations,
        accepted: r.accepted,
        rejected: r.rejected,
        unsupported: r.unsupported,
        tolerance: p.tolerance_m,
    })
}
impl Ground {
    /// Within tolerance above an accepted cell: ground (2). Otherwise former
    /// ground and unclassified (0-2) become 1; noise and other classes are kept.
    pub fn classify(&self, xyz: [f64; 3], class: u8) -> u8 {
        if noise(class) {
            return class;
        }
        let g = self.grid;
        let x = ((xyz[0] - g.origin_x) / g.gsd).floor();
        let y = ((g.origin_y - xyz[1]) / g.gsd).floor();
        let ground = x >= 0. && y >= 0. && x < f64::from(g.width) && y < f64::from(g.height) && {
            let z = self.dtm[y as usize * g.width as usize + x as usize];
            z.is_finite() && xyz[2] - f64::from(z) <= self.tolerance
        };
        if ground {
            GROUND
        } else if class <= GROUND {
            UNCLASSIFIED
        } else {
            class
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const E: f64 = 500000.;
    const N: f64 = 1200000.;
    fn policy() -> Policy {
        Policy {
            gsd: 1.,
            tolerance_m: 0.3,
            max_cells: 1000,
            max_points: 10000,
            pmf: pmf::Policy {
                max_radius: 4,
                initial_threshold_m: 0.2,
                slope: 0.1,
                max_threshold_m: 1.,
                max_work_bytes: 1 << 20,
                max_cell_passes: 1 << 20,
            },
        }
    }
    // 20 x 20 m flat ground at 10 m, 0.5 m spacing, one 4 x 4 m roof at 18 m.
    fn cloud() -> Vec<[f64; 3]> {
        let mut v = Vec::new();
        for i in 0..40 {
            for j in 0..40 {
                let (x, y) = (f64::from(i) * 0.5 + 0.25, f64::from(j) * 0.5 + 0.25);
                let roof = (8. ..12.).contains(&x) && (8. ..12.).contains(&y);
                v.push([E + x, N + y, if roof { 18. } else { 10. }]);
            }
        }
        v
    }
    #[test]
    fn rejects_roof_keeps_ground_and_labels_points() {
        let g = analyse(cloud(), [E, N], [E + 19.75, N + 19.75], policy(), || false).unwrap();
        assert_eq!((g.grid.width, g.grid.height), (20, 20));
        assert_eq!((g.accepted, g.rejected, g.unsupported), (384, 16, 0));
        assert_eq!(g.dtm[0], 10.);
        assert!(g.dtm[10 * 20 + 10].is_nan());
        assert_eq!(g.classify([E + 1.25, N + 1.25, 10.], 0), GROUND);
        assert_eq!(g.classify([E + 1.25, N + 1.25, 10.2], 1), GROUND);
        assert_eq!(g.classify([E + 1.25, N + 1.25, 10.5], 2), UNCLASSIFIED);
        assert_eq!(g.classify([E + 1.25, N + 1.25, 14.], 5), 5);
        assert_eq!(g.classify([E + 10.25, N + 10.25, 18.], 0), UNCLASSIFIED);
        assert_eq!(g.classify([E + 10.25, N + 10.25, 18.], 6), 6);
        assert_eq!(g.classify([E + 1.25, N + 1.25, -50.], 7), 7);
        assert_eq!(g.classify([E - 5., N, 10.], 0), UNCLASSIFIED);
    }
    #[test]
    fn rejects_bad_policy_budget_and_cancel() {
        let b = ([E, N], [E + 19.75, N + 19.75]);
        let bad = Policy {
            tolerance_m: 0.,
            ..policy()
        };
        assert_eq!(
            analyse(cloud(), b.0, b.1, bad, || false).unwrap_err(),
            Error::Invalid
        );
        let small = Policy {
            max_cells: 100,
            ..policy()
        };
        assert_eq!(
            analyse(cloud(), b.0, b.1, small, || false).unwrap_err(),
            Error::Limit
        );
        assert_eq!(
            analyse(cloud(), b.0, b.1, policy(), || true).unwrap_err(),
            Error::Cancelled
        );
        assert_eq!(
            analyse(Vec::new(), b.0, b.1, policy(), || false).unwrap_err(),
            Error::NoGround
        );
        assert!(metric_crs(32648) && metric_crs(5897) && !metric_crs(4326) && !metric_crs(3857));
    }
}
