//! Survey coordinate frames for georeferencing: WGS 84 / VN-2000 geographic,
//! UTM and VN-2000 native Transverse Mercator zones, ellipsoidal or orthometric
//! heights, and a local east-north-up Cartesian frame for bundle adjustment.
//! VN-2000 uses the WGS 84 ellipsoid dimensions, so same-datum conversions need
//! no datum operation. Between datums only EPSG:6960 (3D Helmert) is offered,
//! and callers must add its uncertainty: it is not survey grade.
use super::vertical_grid;
use ovg_spatial::transform::{Helmert7Params, EPSG_6960_VN2000_TO_WGS84, NATIVE_VN2000_ZONES};
use serde::{Deserialize, Serialize};

const A: f64 = 6_378_137.0;
const F: f64 = 1.0 / 298.257_223_563;
const E2: f64 = F * (2.0 - F);
/// Stated one-sigma accuracy of the national EPSG:6960 operation, metres per axis.
pub const EPSG_6960_SIGMA_M: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unsupported,
    Invalid,
    Outside,
    Grid,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Datum {
    Wgs84,
    Vn2000,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Height {
    Ellipsoidal,
    Orthometric,
}
/// A coordinate reference: horizontal EPSG code plus height kind. Coordinates are
/// `[easting, northing, height]`, or `[longitude, latitude, height]` in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crs {
    pub epsg: u32,
    pub height: Height,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tm {
    pub lon0: f64,
    pub k0: f64,
    pub false_easting: f64,
    pub false_northing: f64,
}
impl Crs {
    pub fn datum(self) -> Result<Datum, Error> {
        Ok(self.kind()?.0)
    }
    /// Datum and projection (`None` = geographic degrees).
    pub fn kind(self) -> Result<(Datum, Option<Tm>), Error> {
        let tm = |lon0, k0, fne| Tm {
            lon0,
            k0,
            false_easting: 500_000.,
            false_northing: fne,
        };
        Ok(match self.epsg {
            4326 => (Datum::Wgs84, None),
            4756 => (Datum::Vn2000, None),
            32601..=32660 => (
                Datum::Wgs84,
                Some(tm(f64::from(self.epsg - 32600) * 6. - 183., 0.9996, 0.)),
            ),
            32701..=32760 => (
                Datum::Wgs84,
                Some(tm(
                    f64::from(self.epsg - 32700) * 6. - 183.,
                    0.9996,
                    10_000_000.,
                )),
            ),
            code => {
                let z = NATIVE_VN2000_ZONES
                    .iter()
                    .find(|z| z.code == code)
                    .ok_or(Error::Unsupported)?;
                (
                    Datum::Vn2000,
                    Some(tm(z.central_meridian, z.scale_factor, 0.)),
                )
            }
        })
    }
    pub fn projected(self) -> Result<bool, Error> {
        Ok(self.kind()?.1.is_some())
    }
}
fn kruger() -> (f64, [f64; 4], [f64; 4], [f64; 4]) {
    let n = F / (2. - F);
    let (n2, n3, n4) = (n * n, n * n * n, n * n * n * n);
    let a = A / (1. + n) * (1. + n2 / 4. + n4 / 64.);
    let alpha = [
        n / 2. - 2. / 3. * n2 + 5. / 16. * n3 + 41. / 180. * n4,
        13. / 48. * n2 - 3. / 5. * n3 + 557. / 1440. * n4,
        61. / 240. * n3 - 103. / 140. * n4,
        49561. / 161280. * n4,
    ];
    let beta = [
        n / 2. - 2. / 3. * n2 + 37. / 96. * n3 - 1. / 360. * n4,
        1. / 48. * n2 + 1. / 15. * n3 - 437. / 1440. * n4,
        17. / 480. * n3 - 37. / 840. * n4,
        4397. / 161280. * n4,
    ];
    let delta = [
        2. * n - 2. / 3. * n2 - 2. * n3 + 116. / 45. * n4,
        7. / 3. * n2 - 8. / 5. * n3 - 227. / 45. * n4,
        56. / 15. * n3 - 136. / 35. * n4,
        4279. / 630. * n4,
    ];
    (a, alpha, beta, delta)
}
impl Tm {
    /// Krüger series (4th order in n); sub-millimetre within a few degrees of `lon0`.
    pub fn forward(self, lon: f64, lat: f64) -> Result<[f64; 2], Error> {
        let dl = lon - self.lon0;
        if !lon.is_finite() || !lat.is_finite() || lat.abs() > 84.5 || dl.abs() > 6. {
            return Err(Error::Outside);
        }
        let (a, alpha, _, _) = kruger();
        let e = E2.sqrt();
        let (phi, dl) = (lat.to_radians(), dl.to_radians());
        let t = (phi.tan().asinh() - e * (e * phi.sin()).atanh()).sinh();
        let xi_p = t.atan2(dl.cos());
        let eta_p = (dl.sin() / t.hypot(dl.cos())).asinh();
        let (mut xi, mut eta) = (xi_p, eta_p);
        for (j, aj) in alpha.iter().enumerate() {
            let k = 2. * (j + 1) as f64;
            xi += aj * (k * xi_p).sin() * (k * eta_p).cosh();
            eta += aj * (k * xi_p).cos() * (k * eta_p).sinh();
        }
        Ok([
            self.false_easting + self.k0 * a * eta,
            self.false_northing + self.k0 * a * xi,
        ])
    }
    pub fn inverse(self, e: f64, n: f64) -> Result<[f64; 2], Error> {
        if !e.is_finite() || !n.is_finite() || (e - self.false_easting).abs() > 1_000_000. {
            return Err(Error::Outside);
        }
        let (a, _, beta, delta) = kruger();
        let xi = (n - self.false_northing) / (self.k0 * a);
        let eta = (e - self.false_easting) / (self.k0 * a);
        let (mut xi_p, mut eta_p) = (xi, eta);
        for (j, bj) in beta.iter().enumerate() {
            let k = 2. * (j + 1) as f64;
            xi_p -= bj * (k * xi).sin() * (k * eta).cosh();
            eta_p -= bj * (k * xi).cos() * (k * eta).sinh();
        }
        let chi = (xi_p.sin() / eta_p.cosh()).clamp(-1., 1.).asin();
        let lat = chi
            + delta
                .iter()
                .enumerate()
                .map(|(j, d)| d * (2. * (j + 1) as f64 * chi).sin())
                .sum::<f64>();
        let lon = self.lon0.to_radians() + eta_p.sinh().atan2(xi_p.cos());
        let out = [lon.to_degrees(), lat.to_degrees()];
        if !out.iter().all(|v| v.is_finite()) || out[1].abs() > 84.5 {
            return Err(Error::Outside);
        }
        Ok(out)
    }
}
/// Rows are the east, north and up unit vectors in ECEF at a geodetic position.
pub fn enu_axes(lon: f64, lat: f64) -> [[f64; 3]; 3] {
    let (l, p) = (lon.to_radians(), lat.to_radians());
    [
        [-l.sin(), l.cos(), 0.],
        [-p.sin() * l.cos(), -p.sin() * l.sin(), p.cos()],
        [p.cos() * l.cos(), p.cos() * l.sin(), p.sin()],
    ]
}
pub fn geodetic_to_ecef(lon: f64, lat: f64, h: f64) -> [f64; 3] {
    let (l, p) = (lon.to_radians(), lat.to_radians());
    let n = A / (1. - E2 * p.sin().powi(2)).sqrt();
    [
        (n + h) * p.cos() * l.cos(),
        (n + h) * p.cos() * l.sin(),
        (n * (1. - E2) + h) * p.sin(),
    ]
}
/// Iterative inverse; converges to sub-micrometre for terrestrial heights.
pub fn ecef_to_geodetic(x: [f64; 3]) -> [f64; 3] {
    let p = x[0].hypot(x[1]);
    let lon = x[1].atan2(x[0]);
    let mut lat = x[2].atan2(p * (1. - E2));
    let mut h = 0.;
    for _ in 0..10 {
        let n = A / (1. - E2 * lat.sin().powi(2)).sqrt();
        h = p / lat.cos() - n;
        lat = x[2].atan2(p * (1. - E2 * n / (n + h)));
    }
    [lon.to_degrees(), lat.to_degrees(), h]
}
fn helmert(p: Helmert7Params) -> ([f64; 3], [[f64; 3]; 3]) {
    let r = std::f64::consts::PI / (180. * 3600.);
    let (rx, ry, rz) = (p.rx_arcsec * r, p.ry_arcsec * r, p.rz_arcsec * r);
    let s = 1. + p.ds_ppm * 1e-6;
    // EPSG coordinate-frame rotation convention, as in ovg-spatial's 2D operation.
    (
        [p.dx_m, p.dy_m, p.dz_m],
        [
            [s, s * rz, -s * ry],
            [-s * rz, s, s * rx],
            [s * ry, -s * rx, s],
        ],
    )
}
/// 3D EPSG:6960 between VN-2000 and WGS 84 geocentric coordinates.
pub fn datum_shift(x: [f64; 3], from: Datum, to: Datum) -> [f64; 3] {
    let (t, m) = helmert(EPSG_6960_VN2000_TO_WGS84);
    match (from, to) {
        (Datum::Vn2000, Datum::Wgs84) => {
            std::array::from_fn(|i| t[i] + (0..3).map(|j| m[i][j] * x[j]).sum::<f64>())
        }
        (Datum::Wgs84, Datum::Vn2000) => {
            // Small-angle rotation: inverse of s*R is R^T / s^2 to first order;
            // solve exactly with Cramer's rule instead.
            let b: [f64; 3] = std::array::from_fn(|i| x[i] - t[i]);
            let det = |m: [[f64; 3]; 3]| {
                m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                    - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                    + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
            };
            let d = det(m);
            std::array::from_fn(|k| {
                let mut c = m;
                for i in 0..3 {
                    c[i][k] = b[i];
                }
                det(c) / d
            })
        }
        _ => x,
    }
}
/// Optional user geoid grid, interpreted on the frame datum: `h = H + N`.
pub type Geoid<'a> = Option<&'a vertical_grid::Grid<'a>>;
/// Geodetic longitude, latitude (degrees) and height of the given kind.
pub fn to_geodetic(crs: Crs, xyz: [f64; 3]) -> Result<[f64; 3], Error> {
    let (_, tm) = crs.kind()?;
    if !xyz.iter().all(|v| v.is_finite()) || xyz[2].abs() > 20_000. {
        return Err(Error::Invalid);
    }
    let [lon, lat] = match tm {
        Some(t) => t.inverse(xyz[0], xyz[1])?,
        None if xyz[0].abs() <= 180. && xyz[1].abs() <= 90. => [xyz[0], xyz[1]],
        None => return Err(Error::Invalid),
    };
    Ok([lon, lat, xyz[2]])
}
pub fn from_geodetic(crs: Crs, g: [f64; 3]) -> Result<[f64; 3], Error> {
    let (_, tm) = crs.kind()?;
    Ok(match tm {
        Some(t) => {
            let [e, n] = t.forward(g[0], g[1])?;
            [e, n, g[2]]
        }
        None => g,
    })
}
/// Local tangent-plane Cartesian frame (east, north, up) on one datum. Heights in
/// the frame are ellipsoidal when a geoid grid is supplied, otherwise of `height`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub datum: Datum,
    pub height: Height,
    /// Origin longitude, latitude (degrees), height (metres, of `height` kind).
    pub origin: [f64; 3],
}
impl Frame {
    fn axes(&self) -> ([f64; 3], [[f64; 3]; 3]) {
        (
            geodetic_to_ecef(self.origin[0], self.origin[1], self.origin[2]),
            enu_axes(self.origin[0], self.origin[1]),
        )
    }
    pub fn ecef_to_local(&self, x: [f64; 3]) -> [f64; 3] {
        let (o, r) = self.axes();
        r.map(|row| (0..3).map(|j| row[j] * (x[j] - o[j])).sum())
    }
    pub fn local_to_ecef(&self, v: [f64; 3]) -> [f64; 3] {
        let (o, r) = self.axes();
        std::array::from_fn(|j| o[j] + (0..3).map(|i| r[i][j] * v[i]).sum::<f64>())
    }
    /// Frame-height value for a geodetic height of kind `kind`, if convertible.
    fn frame_height(
        &self,
        lon: f64,
        lat: f64,
        h: f64,
        kind: Height,
        g: Geoid<'_>,
    ) -> Result<f64, Error> {
        if kind == self.height {
            return Ok(h);
        }
        let n = g
            .ok_or(Error::Grid)?
            .interpolate(lon, lat)
            .map_err(|_| Error::Grid)?;
        Ok(if kind == Height::Orthometric {
            h + n
        } else {
            h - n
        })
    }
    /// Convert into the frame. Returns `(local, datum_shifted)`; a shifted point
    /// carries the EPSG:6960 uncertainty and must be weighted accordingly.
    pub fn to_local(
        &self,
        crs: Crs,
        xyz: [f64; 3],
        g: Geoid<'_>,
    ) -> Result<([f64; 3], bool), Error> {
        let [lon, lat, h] = to_geodetic(crs, xyz)?;
        let h = self.frame_height(lon, lat, h, crs.height, g)?;
        let datum = crs.datum()?;
        let x = datum_shift(geodetic_to_ecef(lon, lat, h), datum, self.datum);
        Ok((self.ecef_to_local(x), datum != self.datum))
    }
    pub fn from_local(&self, crs: Crs, v: [f64; 3], g: Geoid<'_>) -> Result<[f64; 3], Error> {
        let datum = crs.datum()?;
        let [lon, lat, h] = ecef_to_geodetic(datum_shift(self.local_to_ecef(v), self.datum, datum));
        let h = if crs.height == self.height {
            h
        } else {
            let n = g
                .ok_or(Error::Grid)?
                .interpolate(lon, lat)
                .map_err(|_| Error::Grid)?;
            if crs.height == Height::Orthometric {
                h - n
            } else {
                h + n
            }
        };
        from_geodetic(crs, [lon, lat, h])
    }
}
/// Big-endian NOAA/PROJ GTX geoid grid: lower-left lat/lon, spacing, rows, columns,
/// then f32 rows south to north. -88.8888 marks no data.
pub fn read_gtx(b: &[u8]) -> Result<([f64; 4], u32, u32, Vec<f32>), Error> {
    if b.len() < 40 {
        return Err(Error::Invalid);
    }
    let f = |i: usize| f64::from_be_bytes(b[i..i + 8].try_into().unwrap_or_default());
    let (lat0, mut lon0, dlat, dlon) = (f(0), f(8), f(16), f(24));
    let rows = i32::from_be_bytes([b[32], b[33], b[34], b[35]]);
    let cols = i32::from_be_bytes([b[36], b[37], b[38], b[39]]);
    if rows < 2
        || cols < 2
        || ![lat0, lon0, dlat, dlon].iter().all(|v| v.is_finite())
        || dlat <= 0.
        || dlon <= 0.
    {
        return Err(Error::Invalid);
    }
    let n = rows as usize * cols as usize;
    if n > 100_000_000 || b.len() != 40 + 4 * n {
        return Err(Error::Invalid);
    }
    if lon0 > 180. {
        lon0 -= 360.;
    }
    let data = b[40..]
        .chunks_exact(4)
        .map(|c| {
            let v = f32::from_be_bytes([c[0], c[1], c[2], c[3]]);
            if (v + 88.8888).abs() < 1e-3 {
                f32::NAN
            } else {
                v
            }
        })
        .collect();
    Ok(([lon0, lat0, dlon, dlat], cols as u32, rows as u32, data))
}
#[cfg(test)]
mod tests {
    use super::*;
    use ovg_spatial::{transform::project_native_vn2000, Coord2D};
    fn crs(epsg: u32) -> Crs {
        Crs {
            epsg,
            height: Height::Ellipsoidal,
        }
    }
    #[test]
    fn tm_round_trip_and_agrees_with_native_vn2000() {
        for (code, lon, lat) in [
            (5899, 107.595, 15.12),
            (5897, 105.8, 21.03),
            (9211, 106.9, 20.9),
        ] {
            let p = from_geodetic(crs(code), [lon, lat, 0.]).unwrap();
            let q = project_native_vn2000(4756, code, Coord2D::new(lon, lat)).unwrap();
            assert!(
                (p[0] - q.x).abs() < 1e-3 && (p[1] - q.y).abs() < 1e-3,
                "{code}"
            );
            let g = to_geodetic(crs(code), p).unwrap();
            assert!((g[0] - lon).abs() < 1e-9 && (g[1] - lat).abs() < 1e-9);
        }
        // UTM 48N agrees with the existing inverse series to centimetres and round trips.
        let p = from_geodetic(crs(32648), [105.85, 21.03, 0.]).unwrap();
        let [lon, lat] = super::super::preview::lonlat(32648, p[0], p[1]).unwrap();
        assert!((lon - 105.85).abs() < 1e-7 && (lat - 21.03).abs() < 1e-7);
        let g = to_geodetic(crs(32648), p).unwrap();
        assert!((g[0] - 105.85).abs() < 1e-10 && (g[1] - 21.03).abs() < 1e-10);
        assert!(to_geodetic(crs(2000), p).is_err());
    }
    #[test]
    fn ecef_frame_and_helmert_round_trip() {
        let x = geodetic_to_ecef(105.85, 21.03, 123.456);
        let g = ecef_to_geodetic(x);
        assert!(
            (g[0] - 105.85).abs() < 1e-11
                && (g[1] - 21.03).abs() < 1e-11
                && (g[2] - 123.456).abs() < 1e-6
        );
        let back = datum_shift(
            datum_shift(x, Datum::Wgs84, Datum::Vn2000),
            Datum::Vn2000,
            Datum::Wgs84,
        );
        assert!((0..3).all(|i| (back[i] - x[i]).abs() < 1e-6));
        let shift = datum_shift(x, Datum::Vn2000, Datum::Wgs84);
        assert!(((shift[0] - x[0]).powi(2) + (shift[1] - x[1]).powi(2)).sqrt() > 100.);
        let f = Frame {
            datum: Datum::Vn2000,
            height: Height::Ellipsoidal,
            origin: [105.8, 21.0, 10.],
        };
        let c = crs(5897);
        let p = from_geodetic(c, [105.801, 21.002, 30.]).unwrap();
        let (v, shifted) = f.to_local(c, p, None).unwrap();
        assert!(!shifted);
        // ~104 m east, ~221 m north, curvature drop ~ 4.7 mm.
        assert!(
            (v[0] - 103.9).abs() < 0.5 && (v[1] - 221.3).abs() < 0.5 && (v[2] - 20.).abs() < 0.02
        );
        let q = f.from_local(c, v, None).unwrap();
        assert!((0..3).all(|i| (q[i] - p[i]).abs() < 1e-6));
        let w = Crs {
            epsg: 32648,
            height: Height::Ellipsoidal,
        };
        assert!(
            f.to_local(w, from_geodetic(w, [105.801, 21.002, 30.]).unwrap(), None)
                .unwrap()
                .1
        );
    }
    #[test]
    fn orthometric_needs_grid_and_gtx_reads() {
        let mut b = Vec::new();
        for v in [20.5f64, 105.5, 1., 1.] {
            b.extend(v.to_be_bytes());
        }
        b.extend(2i32.to_be_bytes());
        b.extend(2i32.to_be_bytes());
        for v in [-20f32, -22., -24., -88.8888] {
            b.extend(v.to_be_bytes());
        }
        let (bounds, w, h, sep) = read_gtx(&b).unwrap();
        assert!(sep[3].is_nan() && bounds == [105.5, 20.5, 1., 1.] && (w, h) == (2, 2));
        let grid = vertical_grid::Grid {
            west: bounds[0],
            south: bounds[1],
            dx: bounds[2],
            dy: bounds[3],
            width: w,
            height: h,
            separation: &[-20., -22., -24., -26.],
            sigma_m: 0.,
        };
        let f = Frame {
            datum: Datum::Vn2000,
            height: Height::Ellipsoidal,
            origin: [105.8, 21.0, 0.],
        };
        let c = Crs {
            epsg: 5897,
            height: Height::Orthometric,
        };
        let p = from_geodetic(c, [105.8, 21.0, 10.]).unwrap();
        assert_eq!(f.to_local(c, p, None), Err(Error::Grid));
        let (v, _) = f.to_local(c, p, Some(&grid)).unwrap();
        // N at (105.8, 21.0) = -21.8 + ... bilinear: x=.3,y=.5 -> -22.6
        assert!((v[2] - (10. - 22.6)).abs() < 1e-6);
        let q = f.from_local(c, v, Some(&grid)).unwrap();
        assert!((q[2] - 10.).abs() < 1e-6);
        b.truncate(41);
        assert!(read_gtx(&b).is_err());
    }
}
