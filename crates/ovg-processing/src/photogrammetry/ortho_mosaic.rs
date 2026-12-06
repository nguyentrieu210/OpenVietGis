//! Production orthomosaic on a DSM. Per output pixel every undistorted view that
//! projects the ground point inside its frame is tested for occlusion by marching
//! the DSM toward the camera; the most nadir visible view wins and views within a
//! score band are feather-blended, so seamlines follow equal-nadir lines and avoid
//! hard steps; image borders are feathered and small DSM holes filled. Output is
//! streamed tile row by tile row into the COG writer.
use super::{
    cog,
    ortho::{Camera, Grid, Ground},
    pipeline::{self, OwnedImage},
    tiles::Window,
};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Source(pipeline::Error),
    Cog(cog::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    /// Views whose nadir score is within this band of the best are blended.
    pub blend_band: f64,
    /// Feather width at image borders, pixels.
    pub border_px: f64,
    /// A DSM cell higher than the ray by more than this occludes it, metres.
    pub occlusion_tolerance_m: f64,
    /// Ray march length and DSM halo, DSM cells.
    pub max_march_cells: u32,
    /// Hole filling passes on the DSM window.
    pub fill_passes: u32,
    /// Decoded image bytes held for one tile.
    pub image_bytes: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            blend_band: 0.03,
            border_px: 24.,
            occlusion_tolerance_m: 0.3,
            max_march_cells: 128,
            fill_passes: 8,
            image_bytes: 1 << 30,
        }
    }
}

/// DSM cells around one output tile, already hole-filled.
pub struct DsmWindow {
    pub grid: Grid,
    pub z: Vec<f32>,
    pub max_z: f32,
}
impl DsmWindow {
    fn at(&self, x: f64, y: f64) -> f32 {
        let c = (x - self.grid.origin_x) / self.grid.gsd - 0.5;
        let r = (self.grid.origin_y - y) / self.grid.gsd - 0.5;
        if c.is_nan()
            || r.is_nan()
            || c < -0.5
            || r < -0.5
            || c > f64::from(self.grid.width) - 0.5
            || r > f64::from(self.grid.height) - 0.5
        {
            return f32::NAN;
        }
        let w = self.grid.width as usize;
        let (c0, r0) = (c.floor().max(0.) as usize, r.floor().max(0.) as usize);
        let (c1, r1) = (
            (c0 + 1).min(w - 1),
            (r0 + 1).min(self.grid.height as usize - 1),
        );
        let (a, b) = ((c - c0 as f64).clamp(0., 1.), (r - r0 as f64).clamp(0., 1.));
        let mut s = 0.;
        let mut wsum = 0.;
        for (cc, rr, ww) in [
            (c0, r0, (1. - a) * (1. - b)),
            (c1, r0, a * (1. - b)),
            (c0, r1, (1. - a) * b),
            (c1, r1, a * b),
        ] {
            let v = self.z[rr * w + cc];
            if v.is_finite() && ww > 0. {
                s += ww * f64::from(v);
                wsum += ww;
            }
        }
        if wsum > 0. {
            (s / wsum) as f32
        } else {
            f32::NAN
        }
    }
    fn fill(&mut self, passes: u32) {
        let (w, h) = (self.grid.width as usize, self.grid.height as usize);
        for _ in 0..passes {
            let src = self.z.clone();
            let mut changed = false;
            for y in 0..h {
                for x in 0..w {
                    if src[y * w + x].is_finite() {
                        continue;
                    }
                    let (mut s, mut n) = (0f64, 0);
                    for (dx, dy) in [
                        (-1, -1),
                        (0, -1),
                        (1, -1),
                        (-1, 0),
                        (1, 0),
                        (-1, 1),
                        (0, 1),
                        (1, 1),
                    ] {
                        let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                        if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                            let v = src[yy as usize * w + xx as usize];
                            if v.is_finite() {
                                s += f64::from(v);
                                n += 1;
                            }
                        }
                    }
                    if n >= 3 {
                        self.z[y * w + x] = (s / f64::from(n)) as f32;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.max_z = self
            .z
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f32::NEG_INFINITY, f32::max);
    }
}

fn project(c: &Camera, p: [f64; 3]) -> Option<[f64; 2]> {
    let v = [p[0] - c.center[0], p[1] - c.center[1], p[2] - c.center[2]];
    let r = c.world_to_camera;
    let d = |i: usize| r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2];
    let z = d(2);
    if !z.is_finite() || z <= 1e-9 {
        return None;
    }
    Some([c.fx * d(0) / z + c.cx, c.fy * d(1) / z + c.cy])
}
fn bilinear(im: &OwnedImage, uv: [f64; 2]) -> Option<[f64; 3]> {
    let [u, v] = uv;
    if u < 0. || v < 0. || u > f64::from(im.width - 1) || v > f64::from(im.height - 1) {
        return None;
    }
    let (x, y) = (u.floor() as usize, v.floor() as usize);
    let w = im.width as usize;
    let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(im.height as usize - 1));
    let (a, b) = (u - x as f64, v - y as f64);
    let p = |xx: usize, yy: usize, k: usize| f64::from(im.rgb[(yy * w + xx) * 3 + k]);
    Some(std::array::from_fn(|k| {
        (1. - b) * ((1. - a) * p(x, y, k) + a * p(x1, y, k))
            + b * ((1. - a) * p(x, y1, k) + a * p(x1, y1, k))
    }))
}
fn visible(dsm: &DsmWindow, p: [f64; 3], c: [f64; 3], p_: &Policy) -> bool {
    let d = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
    let l = d[0].hypot(d[1]);
    if l < 1e-9 {
        return true;
    }
    let step = dsm.grid.gsd;
    let limit = l.min(step * f64::from(p_.max_march_cells));
    let mut t = step;
    while t <= limit {
        let z = p[2] + d[2] * t / l;
        if z > f64::from(dsm.max_z) {
            return true;
        }
        let h = dsm.at(p[0] + d[0] * t / l, p[1] + d[1] * t / l);
        if h.is_finite() && f64::from(h) > z + p_.occlusion_tolerance_m {
            return false;
        }
        t += step;
    }
    true
}
/// Render `out` (RGBA, `w.width*w.height`) for the window `w` of `grid`.
/// With `ground` the cameras are in its frame: scores and the occlusion march
/// stay in the grid CRS, projection uses the exactly mapped ground point.
pub fn render_window(
    grid: Grid,
    w: Window,
    dsm: &DsmWindow,
    images: &[OwnedImage],
    ground: Option<&Ground>,
    p: &Policy,
    out: &mut [u8],
) {
    let centers: Vec<Option<[f64; 3]>> = images
        .iter()
        .map(|im| ground.map_or(Some(im.camera.center), |m| m.to_grid(im.camera.center)))
        .collect();
    let mut cand: Vec<(f64, f64, [f64; 3], [f64; 3])> = Vec::with_capacity(images.len());
    for row in 0..w.height {
        for col in 0..w.width {
            let o = ((row * w.width + col) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[0; 4]);
            let x = grid.origin_x + (f64::from(w.x + col) + 0.5) * grid.gsd;
            let y = grid.origin_y - (f64::from(w.y + row) + 0.5) * grid.gsd;
            let h = dsm.at(x, y);
            if !h.is_finite() {
                continue;
            }
            let g = [x, y, f64::from(h)];
            let Some(gc) = ground.map_or(Some(g), |m| m.to_cameras(g)) else {
                continue;
            };
            cand.clear();
            for (im, c) in images.iter().zip(&centers) {
                let Some(c) = *c else {
                    continue;
                };
                let dist =
                    ((c[0] - g[0]).powi(2) + (c[1] - g[1]).powi(2) + (c[2] - g[2]).powi(2)).sqrt();
                let score = (c[2] - g[2]) / dist;
                if score.is_nan() || score <= 0. {
                    continue;
                }
                let Some(uv) = project(&im.camera, gc) else {
                    continue;
                };
                let Some(rgb) = bilinear(im, uv) else {
                    continue;
                };
                let edge = uv[0]
                    .min(uv[1])
                    .min(f64::from(im.width - 1) - uv[0])
                    .min(f64::from(im.height - 1) - uv[1]);
                let border = (edge / p.border_px).clamp(1e-3, 1.);
                cand.push((score, border, rgb, c));
            }
            cand.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut best = None;
            let (mut acc, mut wsum) = ([0f64; 3], 0f64);
            for &(score, border, rgb, center) in &cand {
                if best.is_some_and(|b: f64| score < b - p.blend_band) {
                    break;
                }
                if !visible(dsm, g, center, p) {
                    continue;
                }
                let b = *best.get_or_insert(score);
                let wgt = ((score - (b - p.blend_band)) / p.blend_band)
                    .clamp(0., 1.)
                    .max(1e-3)
                    * border;
                for k in 0..3 {
                    acc[k] += wgt * rgb[k];
                }
                wsum += wgt;
            }
            if wsum > 0. {
                for k in 0..3 {
                    out[o + k] = (acc[k] / wsum).round().clamp(0., 255.) as u8;
                }
                out[o + 3] = 255;
            }
        }
    }
}

/// Conservative footprint of one camera in `grid` pixels: image border rays hit
/// the planes `z_min` and `z_max`. `None` when a ray misses (oblique/upward view)
/// or the footprint is outside the grid.
pub fn footprint(
    c: &Camera,
    width: u32,
    height: u32,
    grid: Grid,
    z_min: f64,
    z_max: f64,
) -> Option<Window> {
    footprint_with(c, width, height, grid, [z_min, z_max], Some)
}
/// `footprint` of a camera in `ground.frame` (SPEC 100): the planes span the frame
/// heights of `z_min..z_max` over the grid, and each hit maps back exactly.
pub fn footprint_in(
    c: &Camera,
    width: u32,
    height: u32,
    grid: Grid,
    z_min: f64,
    z_max: f64,
    ground: &Ground,
) -> Option<Window> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..25 {
        let (fx, fy) = (f64::from(i % 5) / 4., f64::from(i / 5) / 4.);
        let x = grid.origin_x + fx * f64::from(grid.width) * grid.gsd;
        let y = grid.origin_y - fy * f64::from(grid.height) * grid.gsd;
        for z in [z_min, z_max] {
            let up = ground.to_cameras([x, y, z])?[2];
            (lo, hi) = (lo.min(up), hi.max(up));
        }
    }
    // shortcut: a 5x5 lattice misses the curvature between samples by at most
    // 0.25 m on a 10 km grid, inside the 0.5 m pad; sample denser for larger grids.
    footprint_with(c, width, height, grid, [lo - 0.5, hi + 0.5], |v| {
        ground.to_grid(v)
    })
}
fn footprint_with(
    c: &Camera,
    width: u32,
    height: u32,
    grid: Grid,
    planes: [f64; 2],
    to_grid: impl Fn([f64; 3]) -> Option<[f64; 3]>,
) -> Option<Window> {
    let r = c.world_to_camera;
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for i in 0..=8 {
        let t = f64::from(i) / 8.;
        let (w, h) = (f64::from(width - 1), f64::from(height - 1));
        for [u, v] in [[t * w, 0.], [t * w, h], [0., t * h], [w, t * h]] {
            let dc = [(u - c.cx) / c.fx, (v - c.cy) / c.fy, 1.];
            let dw: [f64; 3] =
                std::array::from_fn(|k| r[0][k] * dc[0] + r[1][k] * dc[1] + r[2][k] * dc[2]);
            for z in planes {
                let s = (z - c.center[2]) / dw[2];
                if !s.is_finite() || s <= 0. {
                    return None;
                }
                let q = to_grid(std::array::from_fn(|k| c.center[k] + s * dw[k]))?;
                for k in 0..2 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
    }
    let x0 = ((lo[0] - grid.origin_x) / grid.gsd).floor() - 2.;
    let x1 = ((hi[0] - grid.origin_x) / grid.gsd).ceil() + 2.;
    let y0 = ((grid.origin_y - hi[1]) / grid.gsd).floor() - 2.;
    let y1 = ((grid.origin_y - lo[1]) / grid.gsd).ceil() + 2.;
    let (x0, y0) = (x0.max(0.), y0.max(0.));
    let (x1, y1) = (
        x1.min(f64::from(grid.width)),
        y1.min(f64::from(grid.height)),
    );
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Window {
        x: x0 as u32,
        y: y0 as u32,
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
    })
}

/// Read the DSM cells covering output window `w` plus `halo` cells, hole-filled.
fn dsm_window(
    f: &mut BufReader<File>,
    dg: Grid,
    og: Grid,
    w: Window,
    halo: u32,
    fill: u32,
) -> Result<DsmWindow, Error> {
    let left = og.origin_x + f64::from(w.x) * og.gsd;
    let right = og.origin_x + f64::from(w.x + w.width) * og.gsd;
    let top = og.origin_y - f64::from(w.y) * og.gsd;
    let bottom = og.origin_y - f64::from(w.y + w.height) * og.gsd;
    let c0 = (((left - dg.origin_x) / dg.gsd).floor() as i64 - i64::from(halo)).max(0);
    let c1 =
        (((right - dg.origin_x) / dg.gsd).ceil() as i64 + i64::from(halo)).min(i64::from(dg.width));
    let r0 = (((dg.origin_y - top) / dg.gsd).floor() as i64 - i64::from(halo)).max(0);
    let r1 = (((dg.origin_y - bottom) / dg.gsd).ceil() as i64 + i64::from(halo))
        .min(i64::from(dg.height));
    let (cw, rh) = ((c1 - c0).max(0) as u32, (r1 - r0).max(0) as u32);
    let grid = Grid {
        origin_x: dg.origin_x + c0 as f64 * dg.gsd,
        origin_y: dg.origin_y - r0 as f64 * dg.gsd,
        gsd: dg.gsd,
        width: cw.max(1),
        height: rh.max(1),
    };
    let mut z = vec![f32::NAN; grid.width as usize * grid.height as usize];
    if cw > 0 && rh > 0 {
        let mut b = vec![0u8; cw as usize * 4];
        for r in 0..rh as usize {
            f.seek(SeekFrom::Start(
                ((r0 as u64 + r as u64) * u64::from(dg.width) + c0 as u64) * 4,
            ))?;
            f.read_exact(&mut b)?;
            for (k, v) in b.chunks_exact(4).enumerate() {
                z[r * cw as usize + k] = f32::from_le_bytes(v.try_into().expect("4 bytes"));
            }
        }
    }
    let mut d = DsmWindow {
        grid,
        z,
        max_z: f32::NEG_INFINITY,
    };
    d.fill(fill);
    Ok(d)
}

/// Stream the orthomosaic of `out_grid` into a COG at `output`.
/// `source.images(window)` returns aligned undistorted views whose footprint
/// intersects the window (in `out_grid` pixels).
pub fn build(
    dsm: &Path,
    dsm_grid: Grid,
    out_grid: Grid,
    epsg: u16,
    metadata: &[(&str, &str)],
    source: &mut impl pipeline::Source,
    output: &Path,
    scratch: &Path,
    p: Policy,
    mut stop: impl FnMut() -> bool,
    mut progress: impl FnMut(u64, u64),
) -> Result<cog::Receipt, Error> {
    if !p.blend_band.is_finite()
        || p.blend_band <= 0.
        || p.blend_band >= 1.
        || !p.border_px.is_finite()
        || p.border_px < 1.
        || !p.occlusion_tolerance_m.is_finite()
        || p.occlusion_tolerance_m < 0.
        || p.max_march_cells == 0
        || p.max_march_cells > 4096
        || p.fill_passes > 64
        || p.image_bytes == 0
    {
        return Err(Error::Invalid);
    }
    let bytes = u64::from(dsm_grid.width) * u64::from(dsm_grid.height) * 4;
    if std::fs::metadata(dsm)?.len() != bytes {
        return Err(Error::Invalid);
    }
    let mut f = BufReader::with_capacity(1 << 16, File::open(dsm)?);
    let total = u64::from(out_grid.height.div_ceil(cog::TILE));
    let mut done = 0;
    let mut failure = None;
    let mut tile = vec![0u8; (cog::TILE * cog::TILE * 4) as usize];
    let halo = p.max_march_cells + p.fill_passes + 2;
    let ground = source.ground();
    let r = cog::write(
        output,
        scratch,
        cog::Kind::Rgba,
        out_grid,
        epsg,
        metadata,
        |y0, rows, band| {
            let mut x = 0;
            while x < out_grid.width {
                let w = Window {
                    x,
                    y: y0,
                    width: (out_grid.width - x).min(cog::TILE),
                    height: rows,
                };
                let run = (|| {
                    let images = source.images(w, p.image_bytes).map_err(Error::Source)?;
                    let d = dsm_window(&mut f, dsm_grid, out_grid, w, halo, p.fill_passes)?;
                    render_window(
                        out_grid,
                        w,
                        &d,
                        &images,
                        ground.as_ref(),
                        &p,
                        &mut tile[..(w.width * w.height * 4) as usize],
                    );
                    Ok::<(), Error>(())
                })();
                if let Err(e) = run {
                    failure = Some(e);
                    return Err(cog::Error::Invalid);
                }
                for r in 0..rows as usize {
                    let s = r * w.width as usize * 4;
                    let d = (r * out_grid.width as usize + x as usize) * 4;
                    band[d..d + w.width as usize * 4]
                        .copy_from_slice(&tile[s..s + w.width as usize * 4]);
                }
                x += cog::TILE;
            }
            done += 1;
            progress(done, total);
            Ok(())
        },
        &mut stop,
    );
    match (r, failure) {
        (_, Some(e)) => Err(e),
        (Err(cog::Error::Cancelled), None) => Err(Error::Cancelled),
        (Err(e), None) => Err(Error::Cog(e)),
        (Ok(r), None) => Ok(r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn camera(x: f64) -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            center: [x, 0., 100.],
            fx: 100.,
            fy: 100.,
            cx: 50.,
            cy: 50.,
        }
    }
    fn image(x: f64, value: u8) -> OwnedImage {
        OwnedImage {
            camera: camera(x),
            width: 101,
            height: 101,
            rgb: Arc::from(vec![value; 101 * 101 * 3]),
        }
    }
    fn flat(z: f32) -> DsmWindow {
        let grid = Grid {
            origin_x: -50.,
            origin_y: 50.,
            gsd: 1.,
            width: 100,
            height: 100,
        };
        DsmWindow {
            grid,
            z: vec![z; 10000],
            max_z: z,
        }
    }
    #[test]
    fn occluded_view_is_replaced_and_seam_is_feathered() {
        // Nadir score differences are ~dx/500 here; a 0.005 band blends over ±2.5 m.
        let p = Policy {
            border_px: 1.,
            blend_band: 0.005,
            ..Policy::default()
        };
        let g = Grid {
            origin_x: -10.,
            origin_y: 1.,
            gsd: 1.,
            width: 20,
            height: 1,
        };
        let w = Window {
            x: 0,
            y: 0,
            width: 20,
            height: 1,
        };
        let imgs = [image(-10., 0), image(10., 200)];
        let mut out = vec![0u8; 80];
        render_window(g, w, &flat(0.), &imgs, None, &p, &mut out);
        // Far left takes image A only, far right image B only, the middle blends.
        assert_eq!(&out[..4], &[0, 0, 0, 255]);
        assert_eq!(&out[76..], &[200, 200, 200, 255]);
        let mid = out[10 * 4];
        assert!(mid > 0 && mid < 200, "{mid}");
        let reds: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
        assert!(reds.windows(2).all(|v| v[1] >= v[0]), "{reds:?}");
        // A 30 m wall over x -10..-6. Ground x=-4.5: camera A (x=-12) is the most nadir
        // but its ray hits the wall, so camera B (x=12) must color the pixel.
        let one = Window {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let g3 = Grid {
            origin_x: -5.,
            origin_y: 1.,
            gsd: 1.,
            width: 1,
            height: 1,
        };
        let pair = [image(-12., 0), image(12., 200)];
        let mut o = [0u8; 4];
        render_window(g3, one, &flat(0.), &pair, None, &p, &mut o);
        assert_eq!(o, [0, 0, 0, 255]);
        let mut d = flat(0.);
        for y in 0..100 {
            for x in 0..100 {
                if (40..44).contains(&x) {
                    d.z[y * 100 + x] = 30.;
                }
            }
        }
        d.max_z = 30.;
        render_window(g3, one, &d, &pair, None, &p, &mut o);
        assert_eq!(o, [200, 200, 200, 255]);
        // A hole in the DSM is filled from its neighbours before rendering.
        let mut holed = flat(5.);
        holed.z[50 * 100 + 50] = f32::NAN;
        holed.fill(2);
        assert_eq!(holed.z[50 * 100 + 50], 5.);
    }
    struct Fixed(Vec<OwnedImage>);
    impl pipeline::Source for Fixed {
        fn dem(&mut self, _: Window, _: u64) -> Result<Vec<f32>, pipeline::Error> {
            Err(pipeline::Error::Invalid)
        }
        fn images(&mut self, _: Window, _: u64) -> Result<Vec<OwnedImage>, pipeline::Error> {
            Ok(self
                .0
                .iter()
                .map(|i| OwnedImage {
                    camera: i.camera,
                    width: i.width,
                    height: i.height,
                    rgb: i.rgb.clone(),
                })
                .collect())
        }
    }
    #[test]
    fn streamed_cog_reads_back() {
        let d = std::env::temp_dir().join(format!("ovg-ortho-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&d).unwrap();
        let dg = Grid {
            origin_x: -20.,
            origin_y: 20.,
            gsd: 1.,
            width: 40,
            height: 40,
        };
        let mut raw = vec![0u8; 40 * 40 * 4];
        raw[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        std::fs::write(d.join("dsm.raw"), raw).unwrap();
        let og = Grid {
            origin_x: -15.,
            origin_y: 5.,
            gsd: 0.1,
            width: 300,
            height: 20,
        };
        let out = d.join("ortho.tif");
        let mut ticks = 0;
        let r = build(
            &d.join("dsm.raw"),
            dg,
            og,
            32648,
            &[("PRODUCT", "orthomosaic")],
            &mut Fixed(vec![image(0., 100)]),
            &out,
            &d,
            Policy::default(),
            || false,
            |n, t| {
                ticks += 1;
                assert_eq!((n, t), (1, 1));
            },
        )
        .unwrap();
        assert_eq!((r.levels, ticks), (2, 1));
        let i = cog::inspect(&out).unwrap();
        assert_eq!(
            (i.kind, i.epsg, i.gsd, i.origin_x),
            (cog::Kind::Rgba, 32648, 0.1, -15.)
        );
        let t = cog::read_tile(&out, &i, 0, 1).unwrap();
        assert_eq!(&t[..4], &[100, 100, 100, 255]);
        assert_eq!(&t[60 * 4..61 * 4], &[0, 0, 0, 0]);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn footprint_covers_nadir_image() {
        let g = Grid {
            origin_x: -100.,
            origin_y: 100.,
            gsd: 1.,
            width: 200,
            height: 200,
        };
        let f = footprint(&camera(0.), 101, 101, g, 0., 10.).unwrap();
        // 100 px at f=100 from 100 m covers 100 m: x -50..50 -> cols 50..150 (+2 margin).
        assert_eq!((f.x, f.width), (48, 104));
        let mut up = camera(0.);
        up.world_to_camera = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        assert!(footprint(&up, 101, 101, g, 0., 10.).is_none());
    }
    /// SPEC 100 slice 2c: a camera of an east/north/up frame 2.5 km from its
    /// origin colours the UTM cell of the surface point it sees, and its
    /// footprint lands on that cell; read as UTM coordinates it sees nothing.
    #[test]
    fn enu_camera_renders_and_bounds_through_the_ground_map() {
        use crate::photogrammetry::geodesy::{Crs, Datum, Frame, Height};
        let ground = Ground {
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
        let mut cam = camera(0.);
        cam.center = [2000., -1500., 100.];
        // Surface point 5 m above the tangent plane: pixel (71.05, 60.53).
        let v = [2020., -1510., 5.];
        let (u, r) = (50. + 100. * 20. / 95., 50. + 100. * 10. / 95.);
        let mut rgb = vec![0u8; 101 * 101 * 3];
        for y in r as usize - 2..=r as usize + 3 {
            for x in u as usize - 2..=u as usize + 3 {
                rgb[(y * 101 + x) * 3] = 255;
            }
        }
        let im = [OwnedImage {
            camera: cam,
            width: 101,
            height: 101,
            rgb: Arc::from(rgb),
        }];
        let p = ground.to_grid(v).unwrap();
        let dsm = DsmWindow {
            grid: Grid {
                origin_x: p[0] - 0.15,
                origin_y: p[1] + 0.15,
                gsd: 0.1,
                width: 3,
                height: 3,
            },
            z: vec![p[2] as f32; 9],
            max_z: p[2] as f32,
        };
        let cell = Grid {
            origin_x: p[0] - 0.05,
            origin_y: p[1] + 0.05,
            gsd: 0.1,
            width: 1,
            height: 1,
        };
        let one = Window {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let mut o = [0u8; 4];
        render_window(
            cell,
            one,
            &dsm,
            &im,
            Some(&ground),
            &Policy::default(),
            &mut o,
        );
        assert_eq!(o, [255, 0, 0, 255]);
        render_window(cell, one, &dsm, &im, None, &Policy::default(), &mut o);
        assert_eq!(o, [0; 4]);
        let g = Grid {
            origin_x: p[0] - 100.,
            origin_y: p[1] + 100.,
            gsd: 1.,
            width: 200,
            height: 200,
        };
        let f = footprint_in(&cam, 101, 101, g, p[2] - 1., p[2] + 1., &ground).unwrap();
        assert!(f.x <= 100 && 100 < f.x + f.width && f.y <= 100 && 100 < f.y + f.height);
        // About 95 m seen from 95 m with f = 100 px, plus the margin.
        assert!((95..=106).contains(&f.width), "{f:?}");
        assert!(footprint(&cam, 101, 101, g, p[2] - 1., p[2] + 1.).is_none());
    }
}
