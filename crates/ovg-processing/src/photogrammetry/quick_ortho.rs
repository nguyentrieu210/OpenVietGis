//! GPS-positioned quick orthomosaic preview. Not survey/GCP qualification,
//! dense reconstruction, ground classification, or an independently verified DEM.
#![cfg(windows)]
use super::{
    alignment3d,
    colmap_model::{self, Alignment},
    disk_store, exif, flight, geotiff, images, ingest, jpeg_source, mosaic_export,
    ortho::{self, Grid},
    pipeline,
    survey::Control,
    tiles, windows_input_view,
};
use ovg_spatial::{transform::project_wgs84_utm, Coord2D};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Source,
    Model,
    Gps,
    Fit,
    Surface,
    Coverage,
    Lens,
    Render(pipeline::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub input_sha256: String,
    pub model_sha256: String,
    pub epsg: u16,
    pub gps_cameras: usize,
    pub fit_cameras: usize,
    pub gps_xy_fit_rmse_m: f64,
    pub gps_z_fit_rmse_m: f64,
    pub sparse_points: usize,
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub width: u32,
    pub height: u32,
    pub dem_covered: u64,
    pub ortho_covered: u64,
    pub pixels: u64,
    pub tiles: usize,
    pub revision: u64,
    pub written_bytes: u64,
    pub ortho_sha256: String,
    pub dem_sha256: String,
    pub vertical_datum: String,
    pub method: String,
    #[serde(default)]
    pub source_mode: String,
    #[serde(default)]
    pub original_width: u32,
    #[serde(default)]
    pub original_height: u32,
    #[serde(default)]
    pub decoded_width: u32,
    #[serde(default)]
    pub decoded_height: u32,
    #[serde(default)]
    pub images_used: usize,
    #[serde(default)]
    pub estimated_native_gsd: f64,
}
pub struct Request<'a> {
    pub source: &'a Path,
    pub model: &'a Path,
    pub output: &'a Path,
    pub count: u32,
    pub bytes: u64,
    pub input_sha256: &'a str,
    pub model_sha256: &'a str,
    pub registered: usize,
    pub requested_gsd: f64,
    pub original_resolution: bool,
}
fn stop(c: &AtomicBool) -> Result<(), Error> {
    if c.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
fn read_bounded(p: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let m = fs::symlink_metadata(p)?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() == 0 || m.len() > cap {
        return Err(Error::Invalid);
    }
    let mut b = Vec::new();
    File::open(p)?.take(cap + 1).read_to_end(&mut b)?;
    if b.len() as u64 != m.len() {
        return Err(Error::Invalid);
    }
    Ok(b)
}
fn write(p: &Path, b: &[u8]) -> Result<String, Error> {
    let mut f = OpenOptions::new().create_new(true).write(true).open(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(format!("{:x}", Sha256::digest(b)))
}
fn apply(a: Alignment, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| {
        a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * p[j]).sum::<f64>()
    })
}
fn quantile(mut v: Vec<f64>, q: f64) -> Result<f64, Error> {
    if v.is_empty() || v.iter().any(|x| !x.is_finite()) {
        return Err(Error::Invalid);
    }
    v.sort_by(f64::total_cmp);
    Ok(v[((v.len() - 1) as f64 * q).round() as usize])
}
fn gps_fit(
    views: &[colmap_model::View],
    gps: &BTreeMap<String, exif::Gps>,
) -> Result<(u16, Alignment, usize, usize, alignment3d::Check), Error> {
    let positions: Vec<_> = views
        .iter()
        .filter_map(|v| {
            gps.get(&v.name)
                .and_then(|g| g.altitude_m.map(|z| (v.camera.center, *g, z)))
        })
        .filter(|(_, g, z)| {
            g.latitude.is_finite() && g.longitude.is_finite() && z.is_finite() && z.abs() < 12000.
        })
        .collect();
    let n = positions.len();
    if n < 6 || n * 100 < views.len() * 70 {
        return Err(Error::Gps);
    }
    let lat = quantile(positions.iter().map(|p| p.1.latitude).collect(), 0.5)?;
    let lon = quantile(positions.iter().map(|p| p.1.longitude).collect(), 0.5)?;
    if !(-80. ..=84.).contains(&lat) || !(-180. ..=180.).contains(&lon) {
        return Err(Error::Gps);
    }
    let zone = (((lon + 180.) / 6.).floor() as u16 + 1).clamp(1, 60);
    let epsg = if lat >= 0. {
        32600 + zone
    } else {
        32700 + zone
    };
    let mut controls = Vec::new();
    for (local, g, z) in positions {
        let p = project_wgs84_utm(epsg, Coord2D::new(g.longitude, g.latitude))
            .map_err(|_| Error::Gps)?;
        controls.push(Control {
            local,
            target: [p.x, p.y, z],
            weight: 1.,
        });
    }
    let mut fit = alignment3d::fit(&controls).map_err(|_| Error::Fit)?;
    let mut active = controls.clone();
    for _ in 0..3 {
        let residuals: Vec<_> = active
            .iter()
            .map(|p| {
                let q = apply(fit, p.local);
                (q[0] - p.target[0])
                    .hypot(q[1] - p.target[1])
                    .hypot(q[2] - p.target[2])
            })
            .collect();
        let med = quantile(residuals.clone(), 0.5)?;
        let mad = quantile(residuals.iter().map(|r| (r - med).abs()).collect(), 0.5)?;
        let threshold = (med + 4.5 * 1.4826 * mad).clamp(2., 30.);
        let kept: Vec<_> = active
            .iter()
            .zip(residuals)
            .filter(|(_, r)| *r <= threshold)
            .map(|(c, _)| *c)
            .collect();
        if kept.len() < 6 || kept.len() * 100 < n * 70 {
            return Err(Error::Fit);
        }
        if kept.len() == active.len() {
            break;
        }
        fit = alignment3d::fit(&kept).map_err(|_| Error::Fit)?;
        active = kept;
    }
    let check = alignment3d::check(fit, &active).map_err(|_| Error::Fit)?;
    // GPS fit is an internal consistency metric, not independent map accuracy.
    if check.xy_rmse > 15. || check.z_rmse > 20. || !fit.scale.is_finite() || fit.scale <= 0. {
        return Err(Error::Fit);
    }
    Ok((epsg, fit, n, active.len(), check))
}
fn source_gps(
    q: &Request,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<BTreeMap<String, exif::Gps>, Error> {
    let (rows, digest, total) =
        ingest::read_manifest(q.source, q.count, q.bytes).map_err(|_| Error::Source)?;
    if digest != q.input_sha256 || total != q.bytes {
        return Err(Error::Source);
    }
    let paths = ingest::reference_paths(q.source, q.count, q.bytes, q.input_sha256)
        .map_err(|_| Error::Source)?
        .unwrap_or_else(|| {
            rows.iter()
                .map(|r| q.source.join("images").join(&r.name))
                .collect()
        });
    let mut result = BTreeMap::new();
    let mut done = 0u64;
    for (row, p) in rows.iter().zip(paths) {
        stop(cancel)?;
        let m = fs::symlink_metadata(&p).map_err(|_| Error::Source)?;
        if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() != row.bytes {
            return Err(Error::Source);
        }
        let mut f = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&p)
            .map_err(|_| Error::Source)?;
        let hash = windows_input_view::hash_locked(
            &mut f,
            row.bytes,
            || cancel.load(Ordering::Acquire),
            |n| progress(done + n, q.bytes),
        )
        .map_err(|_| {
            if cancel.load(Ordering::Acquire) {
                Error::Cancelled
            } else {
                Error::Source
            }
        })?;
        if hash != row.sha256 {
            return Err(Error::Source);
        }
        f.seek(SeekFrom::Start(0))?;
        let mut head = Vec::new();
        (&mut f).take(1 << 20).read_to_end(&mut head)?;
        if let Ok(Some(meta)) = exif::jpeg(&head, 1 << 20) {
            if let Some(g) = meta.gps {
                result.insert(row.name.clone(), g);
            }
        }
        done += row.bytes;
        progress(done, q.bytes);
    }
    if done != q.bytes {
        return Err(Error::Source);
    }
    Ok(result)
}
fn read_points(root: &Path, a: Alignment, cancel: &AtomicBool) -> Result<Vec<[f64; 3]>, Error> {
    let bytes = read_bounded(&root.join("model-text/points3D.txt"), 64 << 20)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::Model)?;
    let mut points = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if points.len() >= 250_000 {
            return Err(Error::Limit);
        }
        stop(cancel)?;
        let mut v = line.split_whitespace();
        let _: u64 = v
            .next()
            .ok_or(Error::Model)?
            .parse()
            .map_err(|_| Error::Model)?;
        let mut p = [0.; 3];
        for x in &mut p {
            *x = v
                .next()
                .ok_or(Error::Model)?
                .parse::<f64>()
                .map_err(|_| Error::Model)?;
        }
        for _ in 0..3 {
            let _: u8 = v
                .next()
                .ok_or(Error::Model)?
                .parse()
                .map_err(|_| Error::Model)?;
        }
        let err: f64 = v
            .next()
            .ok_or(Error::Model)?
            .parse()
            .map_err(|_| Error::Model)?;
        let track = v.count();
        if track % 2 != 0 {
            return Err(Error::Model);
        }
        if err.is_finite()
            && err >= 0.
            && err <= 4.
            && track >= 4
            && p.iter().all(|x| x.is_finite())
        {
            let w = apply(a, p);
            if w.iter().all(|x| x.is_finite()) {
                points.push(w);
            }
        }
    }
    if points.len() < 30 {
        return Err(Error::Surface);
    }
    Ok(points)
}
fn extent(p: &[[f64; 3]], i: usize) -> (f64, f64) {
    p.iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p[i]), hi.max(p[i]))
        })
}
fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}
fn hull(points: &[[f64; 3]]) -> Vec<[f64; 2]> {
    let mut p: Vec<_> = points.iter().map(|v| [v[0], v[1]]).collect();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    let mut a = Vec::new();
    for &q in &p {
        while a.len() >= 2 && cross(a[a.len() - 2], a[a.len() - 1], q) <= 0. {
            a.pop();
        }
        a.push(q);
    }
    let mut b = Vec::new();
    for &q in p.iter().rev() {
        while b.len() >= 2 && cross(b[b.len() - 2], b[b.len() - 1], q) <= 0. {
            b.pop();
        }
        b.push(q);
    }
    a.pop();
    b.pop();
    a.extend(b);
    a
}
fn inside(h: &[[f64; 2]], p: [f64; 2]) -> bool {
    h.len() >= 3 && (0..h.len()).all(|i| cross(h[i], h[(i + 1) % h.len()], p) >= -1e-7)
}
/// Coarse, bounded IDW from nearby sparse points; no unsupported extrapolation.
/// Fine output uses bilinear interpolation of four supported coarse nodes.
fn build_surface(
    points: &[[f64; 3]],
    g: Grid,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Vec<f32>, Error> {
    let polygon = hull(points);
    if polygon.len() < 3 {
        return Err(Error::Surface);
    }
    let area = (g.width as f64 * g.gsd) * (g.height as f64 * g.gsd);
    let step = (area / (points.len() as f64))
        .sqrt()
        .min(10.)
        .max(g.gsd * 2.)
        .max(0.5);
    let cw = (g.width as f64 * g.gsd / step).ceil() as usize + 1;
    let ch = (g.height as f64 * g.gsd / step).ceil() as usize + 1;
    if cw.checked_mul(ch).is_none_or(|n| n > 1_000_000) {
        return Err(Error::Limit);
    }
    let mut bins: HashMap<(i32, i32), Vec<[f64; 3]>> = HashMap::new();
    for &p in points {
        let key = (
            ((p[0] - g.origin_x) / step).floor() as i32,
            ((g.origin_y - p[1]) / step).floor() as i32,
        );
        bins.entry(key).or_default().push(p);
    }
    let mut coarse = vec![f32::NAN; cw * ch];
    let radius = step * 4.;
    let radius2 = radius * radius;
    let total = (ch + g.height as usize) as u64;
    for y in 0..ch {
        stop(cancel)?;
        for x in 0..cw {
            let p = [g.origin_x + x as f64 * step, g.origin_y - y as f64 * step];
            if !inside(&polygon, p) {
                continue;
            }
            let mut near = [(f64::INFINITY, 0.); 8];
            for dy in -4..=4 {
                for dx in -4..=4 {
                    if let Some(v) = bins.get(&(x as i32 + dx, y as i32 + dy)) {
                        for q in v {
                            let d = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2);
                            if d <= radius2 && d < near[7].0 {
                                near[7] = (d, q[2]);
                                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                            }
                        }
                    }
                }
            }
            let mut w = 0.;
            let mut z = 0.;
            let mut n = 0;
            for (dist, h) in near {
                if dist.is_finite() {
                    let a = 1. / dist.max(step * step * 0.01);
                    w += a;
                    z += a * h;
                    n += 1;
                }
            }
            if n >= 3 && w > 0. {
                coarse[y * cw + x] = (z / w) as f32;
            }
        }
        progress(y as u64 + 1, total);
    }
    let mut dem = vec![f32::NAN; g.width as usize * g.height as usize];
    for y in 0..g.height as usize {
        stop(cancel)?;
        let v = (y as f64 + 0.5) * g.gsd / step;
        let iy = v.floor() as usize;
        let fy = v - iy as f64;
        for x in 0..g.width as usize {
            let u = (x as f64 + 0.5) * g.gsd / step;
            let ix = u.floor() as usize;
            let fx = u - ix as f64;
            if ix + 1 >= cw || iy + 1 >= ch {
                continue;
            }
            let a = coarse[iy * cw + ix];
            let b = coarse[iy * cw + ix + 1];
            let c = coarse[(iy + 1) * cw + ix];
            let d = coarse[(iy + 1) * cw + ix + 1];
            if [a, b, c, d].iter().all(|x| x.is_finite()) {
                dem[y * g.width as usize + x] = ((1. - fy) * ((1. - fx) * a as f64 + fx * b as f64)
                    + fy * ((1. - fx) * c as f64 + fx * d as f64))
                    as f32;
            }
        }
        progress((ch + y + 1) as u64, total);
    }
    Ok(dem)
}
/// Camera footprint bound over supported height interval. Near-horizontal rays
/// keep the camera as an unrestricted candidate rather than incorrectly cull it.
fn footprints(
    views: &[colmap_model::View],
    a: Alignment,
    g: Grid,
    zlo: f64,
    zhi: f64,
) -> BTreeMap<String, tiles::Window> {
    let mut result = BTreeMap::new();
    for v in views {
        let Ok(c) = colmap_model::align(v, a) else {
            continue;
        };
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut valid = true;
        for u in [0., v.width as f64 - 1.] {
            for w in [0., v.height as f64 - 1.] {
                let ray = [(u - c.cx) / c.fx, (w - c.cy) / c.fy, 1.];
                let d: [f64; 3] = std::array::from_fn(|i| {
                    (0..3)
                        .map(|j| c.world_to_camera[j][i] * ray[j])
                        .sum::<f64>()
                });
                if d[2].abs() < 1e-5 {
                    valid = false;
                    continue;
                }
                for z in [zlo, zhi] {
                    let t = (z - c.center[2]) / d[2];
                    if t <= 0. || !t.is_finite() {
                        valid = false;
                        continue;
                    }
                    let p = [
                        (c.center[0] + t * d[0] - g.origin_x) / g.gsd,
                        (g.origin_y - c.center[1] - t * d[1]) / g.gsd,
                    ];
                    for i in 0..2 {
                        low[i] = low[i].min(p[i]);
                        high[i] = high[i].max(p[i]);
                    }
                }
            }
        }
        if valid {
            let x = (low[0].floor() - 3.).clamp(0., g.width as f64) as u32;
            let y = (low[1].floor() - 3.).clamp(0., g.height as f64) as u32;
            let x1 = (high[0].ceil() + 3.).clamp(0., g.width as f64) as u32;
            let y1 = (high[1].ceil() + 3.).clamp(0., g.height as f64) as u32;
            // Out-of-grid image gets a non-intersecting, positive-size sentinel window.
            let f = if x1 > x && y1 > y {
                tiles::Window {
                    x,
                    y,
                    width: x1 - x,
                    height: y1 - y,
                }
            } else {
                tiles::Window {
                    x: g.width,
                    y: g.height,
                    width: 1,
                    height: 1,
                }
            };
            result.insert(v.name.clone(), f);
        }
    }
    result
}
pub fn build(
    q: Request,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64, u64),
) -> Result<Receipt, Error> {
    if !q.source.is_absolute()
        || !q.model.is_absolute()
        || !q.output.is_absolute()
        || q.output.exists()
        || !(2..=250).contains(&q.count)
        || q.registered > q.count as usize
        || q.bytes == 0
        || q.bytes > 8 << 30
        || !super::digest(q.input_sha256)
        || !super::digest(q.model_sha256)
        || !q.requested_gsd.is_finite()
        || q.requested_gsd < 0.
        || q.requested_gsd > 10.
    {
        return Err(Error::Invalid);
    }
    stop(cancel)?;
    progress(0, 0, 0);
    let model =
        flight::reopen_model(q.model, q.model_sha256, q.registered, cancel).map_err(|_| {
            if cancel.load(Ordering::Acquire) {
                Error::Cancelled
            } else {
                Error::Model
            }
        })?;
    progress(1, 0, q.bytes);
    let gps = source_gps(&q, cancel, |n, t| progress(1, n, t))?;
    progress(2, 0, 0);
    let (epsg, a, gps_n, fit_n, check) = gps_fit(&model.views, &gps)?;
    let mut points = read_points(q.model, a, cancel)?;
    // Remove severe spatial/elevation outliers using robust quantiles.
    let xr = points.iter().map(|p| p[0]).collect::<Vec<_>>();
    let yr = points.iter().map(|p| p[1]).collect::<Vec<_>>();
    let zr = points.iter().map(|p| p[2]).collect::<Vec<_>>();
    let x0 = quantile(xr.clone(), 0.005)?;
    let x1 = quantile(xr, 0.995)?;
    let y0 = quantile(yr.clone(), 0.005)?;
    let y1 = quantile(yr, 0.995)?;
    let z0 = quantile(zr.clone(), 0.01)?;
    let z1 = quantile(zr, 0.99)?;
    let zpad = ((z1 - z0) * 0.2).clamp(1., 20.);
    points.retain(|p| {
        p[0] >= x0
            && p[0] <= x1
            && p[1] >= y0
            && p[1] <= y1
            && p[2] >= z0 - zpad
            && p[2] <= z1 + zpad
    });
    if points.len() < 30 {
        return Err(Error::Surface);
    }
    let (xmin, xmax) = extent(&points, 0);
    let (ymin, ymax) = extent(&points, 1);
    let (zlo, zhi) = extent(&points, 2);
    let dx = xmax - xmin;
    let dy = ymax - ymin;
    if !(1. ..=20000.).contains(&dx) || !(1. ..=20000.).contains(&dy) {
        return Err(Error::Surface);
    }
    let zmed = quantile(points.iter().map(|p| p[2]).collect(), 0.5)?;
    let mut gsds = Vec::new();
    for v in &model.views {
        let c = colmap_model::align(v, a).map_err(|_| Error::Model)?;
        let h = c.center[2] - zmed;
        if h > 1. && h < 3000. {
            gsds.push(h / c.fx.min(c.fy));
        }
    }
    if gsds.len() * 100 < model.views.len() * 70 {
        return Err(Error::Fit);
    }
    let preview_native = quantile(gsds, 0.5)?;
    let originals = if q.original_resolution {
        Some(super::full_ortho::load(&q, &model.views, a, zmed, cancel)?)
    } else {
        None
    };
    let native = originals.as_ref().map_or(preview_native, |s| s.native_gsd);
    let requested = if q.requested_gsd == 0. {
        if q.original_resolution {
            0.05
        } else {
            0.25
        }
    } else {
        q.requested_gsd
    };
    let gsd = if q.original_resolution {
        requested
            .max(native)
            .max(0.02)
            .max((dx * dy / 15_800_000.).sqrt())
            .max(dx / 8192.)
            .max(dy / 8192.)
    } else {
        requested
            .max(native)
            .max(0.25)
            .max((dx * dy / 800_000.).sqrt())
            .max(dx / 1800.)
            .max(dy / 1800.)
    };
    let gsd = if q.original_resolution {
        (gsd * 1000. - 1e-8).ceil() / 1000.
    } else {
        (gsd * 100. - 1e-8).ceil() / 100.
    };
    let g = Grid {
        origin_x: xmin,
        origin_y: ymax,
        gsd,
        width: (dx / gsd).ceil() as u32,
        height: (dy / gsd).ceil() as u32,
    };
    let n = u64::from(g.width) * u64::from(g.height);
    if n == 0
        || n > if q.original_resolution {
            16_000_000
        } else {
            1_000_000
        }
    {
        return Err(Error::Limit);
    }
    progress(3, 0, 0);
    let dem = build_surface(&points, g, cancel, |n, t| progress(3, n, t))?;
    let dem_covered = dem.iter().filter(|z| z.is_finite()).count() as u64;
    if dem_covered * 100 < n * 15 {
        return Err(Error::Coverage);
    }
    stop(cancel)?;
    fs::create_dir(q.output)?;
    let dem_raw = q.output.join("dem.raw");
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&dem_raw)?;
    let mut buf = Vec::with_capacity(256 * 1024);
    for &z in &dem {
        buf.extend(z.to_le_bytes());
        if buf.len() >= 256 * 1024 {
            f.write_all(&buf)?;
            buf.clear();
            stop(cancel)?;
        }
    }
    f.write_all(&buf)?;
    f.sync_all()?;
    drop(f);
    let dem_sha = write(
        &q.output.join("Quick-DEM.tif"),
        &geotiff::elevation(g, epsg, &dem, 128 << 20).map_err(|_| Error::Limit)?,
    )?;
    let store = disk_store::Store::open(q.output).map_err(|_| Error::Invalid)?;
    progress(4, 0, 0);
    let (summary, decoded_width, decoded_height, images_used, original_width, original_height) =
        if let Some(sources) = originals.as_ref() {
            let rendered = super::full_ortho::render(
                sources,
                g,
                epsg,
                &dem,
                &store,
                zlo,
                zhi,
                cancel,
                |n, t| progress(4, n, t),
            )?;
            (
                rendered.summary,
                rendered.decoded_width,
                rendered.decoded_height,
                rendered.images_used,
                sources.width,
                sources.height,
            )
        } else {
            let bounds = footprints(&model.views, a, g, zlo, zhi);
            let mut src = jpeg_source::Source::from_model(
                &model.images,
                dem_raw,
                g.width,
                g.height,
                &model.views,
                a,
                &bounds,
                jpeg_source::Policy {
                    max_compressed_bytes: 64 << 20,
                    max_decode_bytes: 256 << 20,
                    cache_bytes: 192 << 20,
                    header: images::Limits {
                        max_header_bytes: 1 << 20,
                        max_side: 8192,
                        max_pixels: 32_000_000,
                    },
                },
            )
            .map_err(Error::Render)?;
            let policy = pipeline::Policy {
                tiles: tiles::Policy {
                    min_side: 32,
                    max_side: 128,
                    halo_px: 0,
                    bytes_per_pixel: 64,
                    max_working_bytes: 32 << 20,
                    max_tiles: 8192,
                    max_depth: 20,
                },
                source_bytes: 256 << 20,
                tile_bytes: 1 << 20,
                max_samples: 128 * 128 * 256,
                output_bytes: 32 << 20,
            };
            let summary = pipeline::run_parallel_controlled(
                &mut src,
                &store,
                0,
                "preview",
                g,
                epsg,
                policy,
                2,
                cancel,
                |n, t| progress(4, n as u64, t as u64),
            )
            .map_err(Error::Render)?;
            (
                summary,
                model.views.iter().map(|v| v.width).max().unwrap_or(0),
                model.views.iter().map(|v| v.height).max().unwrap_or(0),
                model.views.len(),
                0,
                0,
            )
        };
    drop(dem);
    if summary.covered * 100 < n * 10 {
        return Err(Error::Coverage);
    }
    progress(5, 0, 0);
    stop(cancel)?;
    let ortho = mosaic_export::assemble_rgba(&store, 1, g, epsg, 128 << 20, || {
        cancel.load(Ordering::Acquire)
    })
    .map_err(|_| {
        if cancel.load(Ordering::Acquire) {
            Error::Cancelled
        } else {
            Error::Invalid
        }
    })?;
    let ortho_sha = write(&q.output.join("Quick-Orthomosaic.tif"), &ortho)?;
    // Preserve independently qualified model identity across the entire operation.
    flight::reopen_model(q.model, q.model_sha256, q.registered, cancel)
        .map_err(|_| Error::Model)?;
    stop(cancel)?;
    let receipt = Receipt {
        version: 1,
        input_sha256: q.input_sha256.into(),
        model_sha256: q.model_sha256.into(),
        epsg,
        gps_cameras: gps_n,
        fit_cameras: fit_n,
        gps_xy_fit_rmse_m: check.xy_rmse,
        gps_z_fit_rmse_m: check.z_rmse,
        sparse_points: points.len(),
        origin_x: g.origin_x,
        origin_y: g.origin_y,
        gsd: g.gsd,
        width: g.width,
        height: g.height,
        dem_covered,
        ortho_covered: summary.covered,
        pixels: n,
        tiles: summary.tiles,
        revision: summary.revision,
        written_bytes: summary.written_bytes,
        ortho_sha256: ortho_sha,
        dem_sha256: dem_sha,
        vertical_datum: "EXIF altitude; reference datum unverified".into(),
        method: if q.original_resolution {
            "GPS similarity + sparse IDW + original calibrated lens reprojection; no independent GCP".into()
        } else {
            "GPS similarity + bounded sparse IDW; preview only; no independent GCP".into()
        },
        source_mode: if q.original_resolution {
            "original_calibrated".into()
        } else {
            "alignment_preview".into()
        },
        original_width,
        original_height,
        decoded_width,
        decoded_height,
        images_used,
        estimated_native_gsd: native,
    };
    let data = serde_json::to_vec_pretty(&receipt).map_err(|_| Error::Invalid)?;
    write(&q.output.join("quick-receipt.json"), &data)?;
    progress(6, 1, 1);
    Ok(receipt)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_surface_leaves_outside_hull_empty() {
        let p = vec![
            [0., 0., 10.],
            [10., 0., 10.],
            [0., 10., 10.],
            [2., 2., 10.],
            [4., 2., 10.],
            [2., 4., 10.],
        ];
        let g = Grid {
            origin_x: 0.,
            origin_y: 10.,
            gsd: 0.5,
            width: 20,
            height: 20,
        };
        let z = build_surface(&p, g, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(z.iter().any(|z| z.is_finite()));
        assert!(z[19].is_nan());
        assert!(z
            .iter()
            .filter(|z| z.is_finite())
            .all(|z| (*z - 10.).abs() < 0.01));
    }
}
