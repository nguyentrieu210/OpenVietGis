//! Explicit local geoid/quasigeoid grid interpolation; not a bundled datum.
//! The host qualifies horizontal frame, vertical datum, epoch, grid provenance
//! and independent checkpoints. No extrapolation or silent nodata replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Outside,
    NoData,
    Limit,
}
#[derive(Debug, Clone, Copy)]
pub struct Grid<'a> {
    pub west: f64,
    pub south: f64,
    pub dx: f64,
    pub dy: f64,
    pub width: u32,
    pub height: u32,
    /// Row-major south-to-north, west-to-east separation in metres; NaN nodata.
    pub separation: &'a [f32],
    pub sigma_m: f64,
}
impl Grid<'_> {
    pub fn interpolate(&self, lon: f64, lat: f64) -> Result<f64, Error> {
        let n = u64::from(self.width) * u64::from(self.height);
        if n > 100_000_000 {
            return Err(Error::Limit);
        }
        if self.width < 2
            || self.height < 2
            || self.separation.len() as u64 != n
            || ![
                self.west,
                self.south,
                self.dx,
                self.dy,
                self.sigma_m,
                lon,
                lat,
            ]
            .iter()
            .all(|v| v.is_finite())
            || self.dx <= 0.
            || self.dy <= 0.
            || self.sigma_m < 0.
            || self.west < -180.
            || self.south < -90.
            || self.west + f64::from(self.width - 1) * self.dx > 180.
            || self.south + f64::from(self.height - 1) * self.dy > 90.
        {
            return Err(Error::Invalid);
        }
        let x = (lon - self.west) / self.dx;
        let y = (lat - self.south) / self.dy;
        if x < 0. || y < 0. || x > f64::from(self.width - 1) || y > f64::from(self.height - 1) {
            return Err(Error::Outside);
        }
        let i = (x.floor() as u32).min(self.width - 2);
        let j = (y.floor() as u32).min(self.height - 2);
        let a = x - f64::from(i);
        let b = y - f64::from(j);
        let at = |x: u32, y: u32| {
            f64::from(self.separation[y as usize * self.width as usize + x as usize])
        };
        let z = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)];
        if z.iter().any(|v| !v.is_finite()) {
            return Err(Error::NoData);
        }
        Ok(z[0] * (1. - a) * (1. - b) + z[1] * a * (1. - b) + z[2] * (1. - a) * b + z[3] * a * b)
    }
    /// H = h - N, or normal height = h - height anomaly, as qualified by host.
    pub fn from_ellipsoid(
        &self,
        lon: f64,
        lat: f64,
        h: f64,
        sigma: f64,
    ) -> Result<(f64, f64), Error> {
        if !h.is_finite() || !sigma.is_finite() || sigma < 0. {
            return Err(Error::Invalid);
        }
        let height = h - self.interpolate(lon, lat)?;
        let uncertainty = sigma + self.sigma_m;
        if !height.is_finite() || !uncertainty.is_finite() {
            return Err(Error::Invalid);
        }
        Ok((height, uncertainty))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bilinear_and_height_sign() {
        let g = Grid {
            west: 105.,
            south: 10.,
            dx: 1.,
            dy: 1.,
            width: 2,
            height: 2,
            separation: &[10., 12., 14., 16.],
            sigma_m: 0.1,
        };
        assert_eq!(g.interpolate(105.5, 10.5), Ok(13.));
        assert_eq!(g.from_ellipsoid(105.5, 10.5, 100., 0.2).unwrap().0, 87.);
        assert_eq!(g.interpolate(107., 10.), Err(Error::Outside));
        let g = Grid {
            separation: &[10., 12., f32::NAN, 16.],
            ..g
        };
        assert_eq!(g.interpolate(105.5, 10.5), Err(Error::NoData));
    }
}
