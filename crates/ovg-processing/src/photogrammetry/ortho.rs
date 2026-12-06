//! Bounded reference CPU orthorectification on an existing surface and calibrated cameras.
//! Input images must be undistorted. No occlusion handling or seam optimization yet.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub world_to_camera: [[f64; 3]; 3],
    pub center: [f64; 3],
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
}
pub use ovg_terrain::Grid;
pub struct Image<'a> {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub rgb: &'a [u8],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
/// SPEC 100: cameras of a "Tối ưu camera" run stay in its local east/north/up
/// frame, which no similarity relates to a map projection. Each grid point goes
/// back to that frame exactly before it is projected.
#[derive(Clone)]
pub struct Ground {
    pub frame: super::geodesy::Frame,
    /// CRS and height kind of the grid and its surface heights.
    pub crs: super::geodesy::Crs,
    pub geoid: Option<std::sync::Arc<super::georef_io::Geoid>>,
}
impl Ground {
    /// Grid point (x, y, surface height) in the cameras' frame.
    pub fn to_cameras(&self, p: [f64; 3]) -> Option<[f64; 3]> {
        let g = self.geoid.as_deref().map(super::georef_io::Geoid::grid);
        let (v, _) = self.frame.to_local(self.crs, p, g.as_ref()).ok()?;
        Some(v)
    }
    /// Point of the cameras' frame in the grid CRS.
    pub fn to_grid(&self, v: [f64; 3]) -> Option<[f64; 3]> {
        let g = self.geoid.as_deref().map(super::georef_io::Geoid::grid);
        self.frame.from_local(self.crs, v, g.as_ref()).ok()
    }
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
impl Camera {
    pub(crate) fn valid(self) -> bool {
        let r = self.world_to_camera;
        let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
            - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
            + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
        self.center
            .iter()
            .chain([self.fx, self.fy, self.cx, self.cy].iter())
            .all(|x| x.is_finite())
            && self.fx > 0.
            && self.fy > 0.
            && r.iter().flatten().all(|x| x.is_finite())
            && (det - 1.).abs() < 1e-6
            && (0..3).all(|i| {
                (0..3).all(|j| (dot(r[i], r[j]) - if i == j { 1. } else { 0. }).abs() < 1e-6)
            })
    }
    fn project(self, p: [f64; 3]) -> Option<([f64; 2], f64)> {
        let v = [
            p[0] - self.center[0],
            p[1] - self.center[1],
            p[2] - self.center[2],
        ];
        let x = dot(self.world_to_camera[0], v);
        let y = dot(self.world_to_camera[1], v);
        let z = dot(self.world_to_camera[2], v);
        if !z.is_finite() || z <= 1e-9 {
            return None;
        }
        let uv = [self.fx * x / z + self.cx, self.fy * y / z + self.cy];
        if !uv.iter().all(|x| x.is_finite()) {
            return None;
        }
        // Prefer near-optical-axis views. Not a visibility or surface-normal test.
        let score = z / (x.hypot(y).hypot(z));
        Some((uv, score))
    }
}
fn sample(im: &Image<'_>, uv: [f64; 2]) -> Option<[u8; 3]> {
    let [u, v] = uv;
    if u < 0. || v < 0. || u > f64::from(im.width - 1) || v > f64::from(im.height - 1) {
        return None;
    }
    let x = u.floor() as usize;
    let y = v.floor() as usize;
    let x1 = (x + 1).min(im.width as usize - 1);
    let y1 = (y + 1).min(im.height as usize - 1);
    let a = u - x as f64;
    let b = v - y as f64;
    let mut out = [0; 3];
    let w = im.width as usize;
    for (k, o) in out.iter_mut().enumerate() {
        let p = |xx, yy| f64::from(im.rgb[(yy * w + xx) * 3 + k]);
        *o = ((1. - b) * ((1. - a) * p(x, y) + a * p(x1, y))
            + b * ((1. - a) * p(x, y1) + a * p(x1, y1)))
        .round()
        .clamp(0., 255.) as u8;
    }
    Some(out)
}
/// Reusable dedicated pool, no global Rayon thread-count changes.
pub struct Renderer {
    pool: rayon::ThreadPool,
}
impl Renderer {
    pub fn new(threads: usize) -> Result<Self, Error> {
        if threads == 0 || threads > 32 {
            return Err(Error::Limit);
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|_| Error::Limit)?;
        Ok(Self { pool })
    }
    pub fn render(
        &self,
        grid: Grid,
        dem: &[f32],
        images: &[Image<'_>],
        ground: Option<&Ground>,
        max_output_bytes: u64,
        max_samples: u64,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<u8>, Error> {
        use rayon::prelude::*;
        use std::sync::atomic::Ordering;
        let bytes = validate(grid, dem, images, max_output_bytes, max_samples)?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut out = vec![0; bytes];
        self.pool.install(|| {
            out.par_chunks_mut(4096)
                .enumerate()
                .try_for_each(|(chunk, buf)| {
                    if cancel.load(Ordering::Acquire) {
                        return Err(Error::Cancelled);
                    }
                    for (i, pixel) in buf.chunks_exact_mut(4).enumerate() {
                        let index = chunk * 1024 + i;
                        if i % 128 == 0 && cancel.load(Ordering::Acquire) {
                            return Err(Error::Cancelled);
                        }
                        render_pixel(grid, dem[index], images, ground, index, pixel);
                    }
                    Ok(())
                })
        })?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(out)
    }
}
/// Output RGBA in row-major order, alpha=0 on missing surface or image support.
/// Pixel centers use north-up grid origin. Finite DEM elevations in the same
/// metric frame as cameras are required, or `ground` mapping them into it;
/// NaN means no data.
pub fn render(
    grid: Grid,
    dem: &[f32],
    images: &[Image<'_>],
    ground: Option<&Ground>,
    max_output_bytes: u64,
    max_samples: u64,
) -> Result<Vec<u8>, Error> {
    let bytes = validate(grid, dem, images, max_output_bytes, max_samples)?;
    let mut out = vec![0u8; bytes];
    for (i, pixel) in out.chunks_exact_mut(4).enumerate() {
        render_pixel(grid, dem[i], images, ground, i, pixel);
    }
    Ok(out)
}
fn validate(
    grid: Grid,
    dem: &[f32],
    images: &[Image<'_>],
    max_output_bytes: u64,
    max_samples: u64,
) -> Result<usize, Error> {
    if grid.width == 0
        || grid.height == 0
        || !grid.gsd.is_finite()
        || grid.gsd <= 0.
        || !grid.origin_x.is_finite()
        || !grid.origin_y.is_finite()
        || images.is_empty()
        || images.len() > 256
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(grid.width) * u64::from(grid.height);
    let bytes = n.checked_mul(4).ok_or(Error::Limit)?;
    if bytes > max_output_bytes
        || bytes > 256 * 1024 * 1024
        || n.checked_mul(images.len() as u64).ok_or(Error::Limit)? > max_samples
    {
        return Err(Error::Limit);
    }
    if dem.len() as u64 != n {
        return Err(Error::Invalid);
    }
    for im in images {
        let expected = u64::from(im.width)
            .checked_mul(u64::from(im.height))
            .and_then(|n| n.checked_mul(3));
        if im.width == 0
            || im.height == 0
            || expected != Some(im.rgb.len() as u64)
            || !im.camera.valid()
        {
            return Err(Error::Invalid);
        }
    }
    Ok(bytes as usize)
}
fn render_pixel(
    grid: Grid,
    height: f32,
    images: &[Image<'_>],
    ground: Option<&Ground>,
    i: usize,
    out: &mut [u8],
) {
    if !height.is_finite() {
        return;
    }
    let x = i % grid.width as usize;
    let y = i / grid.width as usize;
    let p = [
        grid.origin_x + (x as f64 + 0.5) * grid.gsd,
        grid.origin_y - (y as f64 + 0.5) * grid.gsd,
        f64::from(height),
    ];
    let Some(p) = ground.map_or(Some(p), |g| g.to_cameras(p)) else {
        return;
    };
    let mut best = -1.;
    for im in images {
        if let Some((uv, score)) = im.camera.project(p) {
            if score > best {
                if let Some(rgb) = sample(im, uv) {
                    out[..3].copy_from_slice(&rgb);
                    out[3] = 255;
                    best = score;
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn camera() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            center: [0., 0., 10.],
            fx: 10.,
            fy: 10.,
            cx: 0.,
            cy: 0.,
        }
    }
    #[test]
    fn projects_and_samples_nadir() {
        let im = Image {
            camera: camera(),
            width: 2,
            height: 2,
            rgb: &[0, 0, 0, 100, 0, 0, 0, 100, 0, 100, 100, 0],
        };
        let grid = Grid {
            origin_x: 0.,
            origin_y: 0.,
            gsd: 1.,
            width: 1,
            height: 1,
        };
        assert_eq!(
            render(grid, &[0.], &[im], None, 4, 1).unwrap(),
            vec![50, 50, 0, 255]
        );
    }
    #[test]
    fn parallel_pixels_match_serial_and_cancel() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let rgb = vec![100; 64 * 64 * 3];
        let im = Image {
            camera: camera(),
            width: 64,
            height: 64,
            rgb: &rgb,
        };
        let grid = Grid {
            origin_x: 0.,
            origin_y: 0.,
            gsd: 0.25,
            width: 64,
            height: 64,
        };
        let mut dem = vec![0.; 4096];
        dem[2000] = f32::NAN;
        let cancel = AtomicBool::new(false);
        let r = Renderer::new(2).unwrap();
        assert_eq!(
            r.render(grid, &dem, &[Image { ..im }], None, 16384, 4096, &cancel)
                .unwrap(),
            render(grid, &dem, &[Image { ..im }], None, 16384, 4096).unwrap()
        );
        cancel.store(true, Ordering::Release);
        assert_eq!(
            r.render(grid, &dem, &[im], None, 16384, 4096, &cancel),
            Err(Error::Cancelled)
        );
    }
    #[test]
    fn nodata_and_limits() {
        let im = Image {
            camera: camera(),
            width: 1,
            height: 1,
            rgb: &[1, 2, 3],
        };
        let grid = Grid {
            origin_x: 0.,
            origin_y: 0.,
            gsd: 1.,
            width: 1,
            height: 1,
        };
        assert_eq!(
            render(grid, &[f32::NAN], &[im], None, 4, 1).unwrap(),
            vec![0; 4]
        );
        let im = Image {
            camera: camera(),
            width: 1,
            height: 1,
            rgb: &[1, 2, 3],
        };
        assert_eq!(render(grid, &[0.], &[im], None, 3, 1), Err(Error::Limit));
    }
    /// SPEC 100 slice 2c: a nadir camera 2.5 km from the frame origin, where the
    /// UTM grid and the tangent plane differ by metres, still sees each surface
    /// point of the grid at its own pixel.
    #[test]
    fn grid_points_reproject_into_enu_cameras_to_a_tenth_of_a_pixel() {
        use crate::photogrammetry::geodesy::{Crs, Datum, Frame, Height};
        let g = Ground {
            frame: Frame {
                datum: Datum::Wgs84,
                height: Height::Ellipsoidal,
                origin: [105.8, 21.0, 20.],
            },
            crs: Crs {
                epsg: 32648,
                height: Height::Ellipsoidal,
            },
            geoid: None,
        };
        let cam = Camera {
            world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            center: [2000., -1500., 120.],
            fx: 400.,
            fy: 400.,
            cx: 200.,
            cy: 150.,
        };
        let mut rgb = vec![0u8; 401 * 301 * 3];
        for (du, dv) in [(0., 0.), (-40., 30.), (50., -25.)] {
            // A surface point 5 m above the tangent plane, and the DSM cell holding it.
            let v = [2000. + du, -1500. + dv, 5.];
            let (want, _) = cam.project(v).unwrap();
            let p = g.to_grid(v).unwrap();
            let (back, _) = cam.project(g.to_cameras(p).unwrap()).unwrap();
            let miss = (back[0] - want[0]).hypot(back[1] - want[1]);
            assert!(miss <= 0.1, "{miss} px");
            // Only that pixel is lit: the cell renders it, and the grid
            // coordinates read as camera coordinates would see nothing.
            rgb.fill(0);
            let (u, w) = (want[0].round() as usize, want[1].round() as usize);
            for y in w - 2..=w + 2 {
                for x in u - 2..=u + 2 {
                    rgb[(y * 401 + x) * 3] = 255;
                }
            }
            let im = Image {
                camera: cam,
                width: 401,
                height: 301,
                rgb: &rgb,
            };
            let cell = Grid {
                origin_x: p[0] - 0.05,
                origin_y: p[1] + 0.05,
                gsd: 0.1,
                width: 1,
                height: 1,
            };
            let dem = [p[2] as f32];
            assert_eq!(
                render(cell, &dem, &[Image { ..im }], Some(&g), 4, 1).unwrap(),
                vec![255, 0, 0, 255]
            );
            assert_eq!(render(cell, &dem, &[im], None, 4, 1).unwrap(), vec![0; 4]);
        }
    }
}
