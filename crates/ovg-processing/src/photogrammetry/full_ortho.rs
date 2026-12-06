//! Original-image orthorectification for an already aligned COLMAP model.
//! Original JPEGs are read only, decoded one at a time. Reproject with the
//! calibrated original lens model instead of enlarging undistorted thumbnails.
//! The sparse surface and GPS fit remain preview-grade, not survey accuracy.
#![cfg(windows)]
use super::{
    colmap_model::{self, Alignment, View},
    disk_store, geotiff, images, ingest,
    ortho::{self, Camera, Grid},
    pipeline,
    quick_ortho::{Error, Request},
    tiles, windows_input_view,
};
use jpeg_decoder::{Decoder, PixelFormat};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Cursor, Read, Seek, SeekFrom},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug)]
struct Intrinsic {
    width: u32,
    height: u32,
    fx: f64,
    fy: f64,
    cx: f64,
    cy: f64,
    k1: f64,
    k2: f64,
}
#[derive(Clone)]
struct Source {
    path: PathBuf,
    bytes: u64,
    sha256: String,
    camera: Camera,
    intr: Intrinsic,
}
pub(super) struct Sources {
    items: Vec<Source>,
    pub width: u32,
    pub height: u32,
    pub native_gsd: f64,
}
pub(super) struct Rendered {
    pub summary: pipeline::ResultSummary,
    pub decoded_width: u32,
    pub decoded_height: u32,
    pub images_used: usize,
}
fn stopped(c: &AtomicBool) -> Result<(), Error> {
    if c.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
fn bounded(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() == 0 || m.len() > cap {
        return Err(Error::Model);
    }
    let mut b = Vec::new();
    File::open(path)?.take(cap + 1).read_to_end(&mut b)?;
    if b.len() as u64 != m.len() {
        return Err(Error::Model);
    }
    Ok(b)
}
struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).ok_or(Error::Limit)?;
        let b = self.b.get(self.pos..end).ok_or(Error::Model)?;
        self.pos = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, Error> {
        let x = f64::from_le_bytes(self.take(8)?.try_into().unwrap());
        if x.is_finite() {
            Ok(x)
        } else {
            Err(Error::Model)
        }
    }
    fn name(&mut self) -> Result<String, Error> {
        let b = self.b.get(self.pos..).ok_or(Error::Model)?;
        let n = b
            .iter()
            .take(256)
            .position(|x| *x == 0)
            .ok_or(Error::Model)?;
        let name = std::str::from_utf8(self.take(n)?)
            .map_err(|_| Error::Model)?
            .to_owned();
        self.take(1)?;
        if !colmap_model::safe_name(&name) {
            return Err(Error::Model);
        }
        Ok(name)
    }
    fn end(&self) -> Result<(), Error> {
        if self.pos == self.b.len() {
            Ok(())
        } else {
            Err(Error::Model)
        }
    }
}
fn parse_cameras(data: &[u8]) -> Result<BTreeMap<u32, Intrinsic>, Error> {
    let mut r = Reader { b: data, pos: 0 };
    let n = r.u64()?;
    if n == 0 || n > 250 {
        return Err(Error::Model);
    }
    let mut map = BTreeMap::new();
    for _ in 0..n {
        let id = r.u32()?;
        let model = r.u32()?;
        let w = r.u64()?;
        let h = r.u64()?;
        if w == 0
            || h == 0
            || w > 32768
            || h > 32768
            || w.checked_mul(h).is_none_or(|n| n > 80_000_000)
        {
            return Err(Error::Limit);
        }
        // COLMAP stable binary IDs: SIMPLE_PINHOLE, PINHOLE, SIMPLE_RADIAL, RADIAL.
        // Other lens models fail explicitly instead of silently using pinhole.
        let (fx, fy, cx, cy, k1, k2) = match model {
            0 => {
                let f = r.f64()?;
                (f, f, r.f64()?, r.f64()?, 0., 0.)
            }
            1 => (r.f64()?, r.f64()?, r.f64()?, r.f64()?, 0., 0.),
            2 => {
                let f = r.f64()?;
                (f, f, r.f64()?, r.f64()?, r.f64()?, 0.)
            }
            3 => {
                let f = r.f64()?;
                (f, f, r.f64()?, r.f64()?, r.f64()?, r.f64()?)
            }
            _ => return Err(Error::Lens),
        };
        if fx <= 0.
            || fy <= 0.
            || cx < 0.
            || cx > w as f64
            || cy < 0.
            || cy > h as f64
            || k1.abs() > 2.
            || k2.abs() > 2.
        {
            return Err(Error::Lens);
        }
        let i = Intrinsic {
            width: w as u32,
            height: h as u32,
            fx,
            fy,
            cx,
            cy,
            k1,
            k2,
        };
        if map.insert(id, i).is_some() {
            return Err(Error::Model);
        }
    }
    r.end()?;
    Ok(map)
}
fn rot(q: [f64; 4]) -> Result<[[f64; 3]; 3], Error> {
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if (n - 1.).abs() > 1e-5 {
        return Err(Error::Model);
    }
    let [w, x, y, z] = q.map(|v| v / n);
    Ok([
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ])
}
fn parse_images(data: &[u8], views: &[View]) -> Result<BTreeMap<String, u32>, Error> {
    let mut r = Reader { b: data, pos: 0 };
    let n = r.u64()?;
    if n != views.len() as u64 || n == 0 || n > 250 {
        return Err(Error::Model);
    }
    let known: BTreeMap<_, _> = views.iter().map(|v| (v.name.as_str(), v)).collect();
    let mut out = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for _ in 0..n {
        let id = r.u32()?;
        let q = [r.f64()?, r.f64()?, r.f64()?, r.f64()?];
        let t = [r.f64()?, r.f64()?, r.f64()?];
        let cid = r.u32()?;
        let name = r.name()?;
        let v = known.get(name.as_str()).ok_or(Error::Model)?;
        if v.id != id || !ids.insert(id) {
            return Err(Error::Model);
        }
        let a = rot(q)?;
        let center: [f64; 3] =
            std::array::from_fn(|i| -(0..3).map(|j| a[j][i] * t[j]).sum::<f64>());
        // Undistortion preserves camera extrinsics; compare against the already
        // verified prepared model, so a different sparse model cannot be substituted.
        for i in 0..3 {
            if (center[i] - v.camera.center[i]).abs() > 1e-5 * (1. + center[i].abs()) {
                return Err(Error::Model);
            }
            for j in 0..3 {
                if (a[i][j] - v.camera.world_to_camera[i][j]).abs() > 1e-5 {
                    return Err(Error::Model);
                }
            }
        }
        let points = r.u64()?;
        if points > 10_000_000 {
            return Err(Error::Limit);
        }
        r.take(
            usize::try_from(points.checked_mul(24).ok_or(Error::Limit)?)
                .map_err(|_| Error::Limit)?,
        )?;
        if out.insert(name, cid).is_some() {
            return Err(Error::Model);
        }
    }
    r.end()?;
    Ok(out)
}
pub(super) fn load(
    q: &Request,
    views: &[View],
    align: Alignment,
    zmed: f64,
    cancel: &AtomicBool,
) -> Result<Sources, Error> {
    stopped(cancel)?;
    let idx = super::flight::model_index(q.model).map_err(|_| Error::Model)?;
    let root = q.model.join("sparse").join(idx.to_string());
    let cameras = parse_cameras(&bounded(&root.join("cameras.bin"), 1 << 20)?)?;
    let mapping = parse_images(&bounded(&root.join("images.bin"), 128 << 20)?, views)?;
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
    let source: BTreeMap<_, _> = rows
        .iter()
        .zip(paths)
        .map(|(r, p)| (r.name.as_str(), (r, p)))
        .collect();
    let mut items = Vec::with_capacity(views.len());
    let mut gsds = Vec::new();
    for v in views {
        stopped(cancel)?;
        let intr = *cameras
            .get(mapping.get(&v.name).ok_or(Error::Model)?)
            .ok_or(Error::Model)?;
        let (r, p) = source.get(v.name.as_str()).ok_or(Error::Source)?;
        if intr.width != r.width || intr.height != r.height {
            return Err(Error::Lens);
        }
        let camera = colmap_model::align(v, align).map_err(|_| Error::Model)?;
        let h = camera.center[2] - zmed;
        if h > 1. && h < 3000. {
            gsds.push(h / intr.fx.min(intr.fy));
        }
        items.push(Source {
            path: p.clone(),
            bytes: r.bytes,
            sha256: r.sha256.clone(),
            camera,
            intr,
        });
    }
    if gsds.len() * 100 < views.len() * 70 {
        return Err(Error::Fit);
    }
    gsds.sort_by(f64::total_cmp);
    let native_gsd = gsds[gsds.len() / 2];
    let width = items
        .iter()
        .map(|s| s.intr.width)
        .max()
        .ok_or(Error::Model)?;
    let height = items
        .iter()
        .map(|s| s.intr.height)
        .max()
        .ok_or(Error::Model)?;
    Ok(Sources {
        items,
        width,
        height,
        native_gsd,
    })
}
/// Projection rectangle for monotonic positive radial models. A negative
/// coefficient uses the whole grid rather than risking lost edge coverage.
fn bbox(s: &Source, g: Grid, zlo: f64, zhi: f64) -> (usize, usize, usize, usize) {
    let full = (0, 0, g.width as usize, g.height as usize);
    let c = s.camera;
    let i = s.intr;
    if i.k1 < 0. || i.k2 < 0. {
        return full;
    }
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for u in [0., i.width as f64] {
        for v in [0., i.height as f64] {
            let ray = [(u - i.cx) / i.fx, (v - i.cy) / i.fy, 1.];
            let d: [f64; 3] =
                std::array::from_fn(|k| (0..3).map(|j| c.world_to_camera[j][k] * ray[j]).sum());
            if d[2].abs() < 1e-6 {
                return full;
            }
            for z in [zlo, zhi] {
                let t = (z - c.center[2]) / d[2];
                if t <= 0. || !t.is_finite() {
                    return full;
                }
                let p = [
                    (c.center[0] + t * d[0] - g.origin_x) / g.gsd,
                    (g.origin_y - c.center[1] - t * d[1]) / g.gsd,
                ];
                for k in 0..2 {
                    low[k] = low[k].min(p[k]);
                    high[k] = high[k].max(p[k]);
                }
            }
        }
    }
    (
        (low[0].floor() - 3.).clamp(0., g.width as f64) as usize,
        (low[1].floor() - 3.).clamp(0., g.height as f64) as usize,
        (high[0].ceil() + 3.).clamp(0., g.width as f64) as usize,
        (high[1].ceil() + 3.).clamp(0., g.height as f64) as usize,
    )
}
struct Decoded {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}
fn decode(s: &Source, gsd: f64, native_gsd: f64, cancel: &AtomicBool) -> Result<Decoded, Error> {
    stopped(cancel)?;
    let m = fs::symlink_metadata(&s.path).map_err(|_| Error::Source)?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() != s.bytes || m.len() > 128 << 20
    {
        return Err(Error::Source);
    }
    let mut f = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&s.path)
        .map_err(|_| Error::Source)?;
    let h =
        windows_input_view::hash_locked(&mut f, s.bytes, || cancel.load(Ordering::Acquire), |_| {})
            .map_err(|_| {
                if cancel.load(Ordering::Acquire) {
                    Error::Cancelled
                } else {
                    Error::Source
                }
            })?;
    if h != s.sha256 {
        return Err(Error::Source);
    }
    f.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::with_capacity(s.bytes as usize);
    (&mut f).take(s.bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != s.bytes {
        return Err(Error::Source);
    }
    let dims = images::jpeg_dimensions(
        &bytes,
        images::Limits {
            max_header_bytes: 1 << 20,
            max_side: 32768,
            max_pixels: 80_000_000,
        },
    )
    .map_err(|_| Error::Source)?;
    if dims.width != s.intr.width || dims.height != s.intr.height {
        return Err(Error::Lens);
    }
    // Decode a genuinely higher-resolution source image. IDCT scaling is
    // chosen only if the decoded sampling remains finer than the target GSD.
    // At fine GSD, use the original full pixel dimensions.
    let floor = if gsd >= 0.10 {
        0.25
    } else if gsd >= 0.05 {
        0.5
    } else {
        1.0
    };
    let ratio = (native_gsd / gsd * 1.5).clamp(floor, 1.);
    let req_w = (s.intr.width as f64 * ratio).ceil() as u16;
    let req_h = (s.intr.height as f64 * ratio).ceil() as u16;
    let mut d = Decoder::new(Cursor::new(&bytes));
    d.set_max_decoding_buffer_size(384 << 20);
    let (w, h) = d.scale(req_w, req_h).map_err(|_| Error::Source)?;
    let pixels = u64::from(w) * u64::from(h);
    if pixels * 16 + bytes.len() as u64 > 384 << 20 {
        return Err(Error::Limit);
    }
    let data = d.decode().map_err(|_| Error::Source)?;
    let info = d.info().ok_or(Error::Source)?;
    if info.width != w || info.height != h {
        return Err(Error::Source);
    }
    let rgb = match info.pixel_format {
        PixelFormat::RGB24 if data.len() as u64 == pixels * 3 => data,
        PixelFormat::L8 if data.len() as u64 == pixels => {
            let mut b = Vec::with_capacity(pixels as usize * 3);
            for x in data {
                b.extend_from_slice(&[x; 3]);
            }
            b
        }
        _ => return Err(Error::Source),
    };
    stopped(cancel)?;
    Ok(Decoded {
        width: w as usize,
        height: h as usize,
        rgb,
    })
}
#[inline]
fn sample(im: &Decoded, u: f64, v: f64) -> Option<[u8; 3]> {
    if !(u >= 0. && v >= 0. && u <= (im.width - 1) as f64 && v <= (im.height - 1) as f64) {
        return None;
    }
    let x = u.floor() as usize;
    let y = v.floor() as usize;
    let x1 = (x + 1).min(im.width - 1);
    let y1 = (y + 1).min(im.height - 1);
    let fx = (u - x as f64) as f32;
    let fy = (v - y as f64) as f32;
    let mut out = [0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let a = im.rgb[(y * im.width + x) * 3 + k] as f32;
        let b = im.rgb[(y * im.width + x1) * 3 + k] as f32;
        let c = im.rgb[(y1 * im.width + x) * 3 + k] as f32;
        let d = im.rgb[(y1 * im.width + x1) * 3 + k] as f32;
        *o = ((a + (b - a) * fx) * (1. - fy) + (c + (d - c) * fx) * fy + 0.5).clamp(0., 255.) as u8;
    }
    Some(out)
}
pub(super) fn render(
    sources: &Sources,
    g: Grid,
    epsg: u16,
    dem: &[f32],
    store: &disk_store::Store,
    zlo: f64,
    zhi: f64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Rendered, Error> {
    let n = u64::from(g.width) * u64::from(g.height);
    if n == 0 || n > 16_000_000 || dem.len() as u64 != n {
        return Err(Error::Limit);
    }
    // Two bounded output rasters (RGBA plus view score), one source image at a
    // time. Output tiled on disk; never decode all 176 photos into memory.
    let mut rgba = vec![0u8; n as usize * 4];
    let mut score = vec![0f32; n as usize];
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .map_err(|_| Error::Limit)?;
    let w = g.width as usize;
    let mut used = 0usize;
    let mut dw = 0u32;
    let mut dh = 0u32;
    let total = sources.items.len() as u64;
    for (index, s) in sources.items.iter().enumerate() {
        stopped(cancel)?;
        let (x0, y0, x1, y1) = bbox(s, g, zlo, zhi);
        if x1 > x0 && y1 > y0 {
            let im = decode(s, g.gsd, sources.native_gsd, cancel)?;
            dw = dw.max(im.width as u32);
            dh = dh.max(im.height as u32);
            used += 1;
            let c = s.camera;
            let i = s.intr;
            let r = c.world_to_camera;
            let sx = im.width as f64 / i.width as f64;
            let sy = im.height as f64 / i.height as f64;
            let row0 = y0 * w;
            let row1 = y1 * w;
            pool.install(|| {
                rgba[row0 * 4..row1 * 4]
                    .par_chunks_mut(w * 4)
                    .zip(score[row0..row1].par_chunks_mut(w))
                    .zip(dem[row0..row1].par_chunks(w))
                    .enumerate()
                    .try_for_each(|(row, ((pixels, best), heights))| {
                        stopped(cancel)?;
                        let dy = g.origin_y - (y0 + row) as f64 * g.gsd - g.gsd * 0.5 - c.center[1];
                        for x in x0..x1 {
                            let height = heights[x];
                            if !height.is_finite() {
                                continue;
                            }
                            let dx = g.origin_x + (x as f64 + 0.5) * g.gsd - c.center[0];
                            let dz = height as f64 - c.center[2];
                            let xx = r[0][0] * dx + r[0][1] * dy + r[0][2] * dz;
                            let yy = r[1][0] * dx + r[1][1] * dy + r[1][2] * dz;
                            let zz = r[2][0] * dx + r[2][1] * dy + r[2][2] * dz;
                            if zz <= 1e-8 {
                                continue;
                            }
                            let u = xx / zz;
                            let v = yy / zz;
                            let rr = u * u + v * v;
                            let weight = (1. / (1. + rr)) as f32;
                            if weight <= best[x] {
                                continue;
                            }
                            let k = 1. + i.k1 * rr + i.k2 * rr * rr;
                            if k <= 0. || !k.is_finite() {
                                continue;
                            }
                            // COLMAP sensor coordinates use half-pixel centers; scale to decoded samples.
                            let px = (i.fx * u * k + i.cx) * sx - 0.5;
                            let py = (i.fy * v * k + i.cy) * sy - 0.5;
                            if let Some(rgb) = sample(&im, px, py) {
                                pixels[4 * x..4 * x + 3].copy_from_slice(&rgb);
                                pixels[4 * x + 3] = 255;
                                best[x] = weight;
                            }
                        }
                        Ok::<(), Error>(())
                    })
            })?;
        }
        progress(index as u64 + 1, total);
    }
    drop(score);
    stopped(cancel)?;
    let covered = rgba.chunks_exact(4).filter(|p| p[3] == 255).count() as u64;
    if covered * 100 < n * 10 || used == 0 {
        return Err(Error::Coverage);
    }
    let mut refs = BTreeMap::new();
    let mut written = 0u64;
    for y in (0..g.height).step_by(256) {
        for x in (0..g.width).step_by(256) {
            stopped(cancel)?;
            let tw = 256.min(g.width - x);
            let th = 256.min(g.height - y);
            let mut pixels = Vec::with_capacity(tw as usize * th as usize * 4);
            for row in y..y + th {
                let at = (row as usize * w + x as usize) * 4;
                pixels.extend_from_slice(&rgba[at..at + tw as usize * 4]);
            }
            let sub = Grid {
                origin_x: g.origin_x + x as f64 * g.gsd,
                origin_y: g.origin_y - y as f64 * g.gsd,
                gsd: g.gsd,
                width: tw,
                height: th,
            };
            let tif = geotiff::rgba(sub, epsg, &pixels, 2 << 20).map_err(|_| Error::Limit)?;
            let (hash, len) = store.put(&tif).map_err(|_| Error::Invalid)?;
            written = written.checked_add(len).ok_or(Error::Limit)?;
            refs.insert(
                format!("X{x}_Y{y}"),
                disk_store::TileRef {
                    window: tiles::Window {
                        x,
                        y,
                        width: tw,
                        height: th,
                    },
                    sha256: hash,
                    bytes: len,
                },
            );
        }
    }
    let count = refs.len();
    let revision = store
        .publish(0, "preview", epsg, refs)
        .map_err(|_| Error::Invalid)?;
    Ok(Rendered {
        summary: pipeline::ResultSummary {
            revision,
            tiles: count,
            pixels: n,
            covered,
            written_bytes: written,
        },
        decoded_width: dw,
        decoded_height: dh,
        images_used: used,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_simple_radial_keeps_sensor_dimensions() {
        let mut b = Vec::new();
        b.extend(1u64.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(2u32.to_le_bytes());
        b.extend(5472u64.to_le_bytes());
        b.extend(3648u64.to_le_bytes());
        for v in [4181.8f64, 2736., 1824., 0.009] {
            b.extend(v.to_le_bytes());
        }
        let c = parse_cameras(&b).unwrap();
        let c = c[&1];
        assert_eq!((c.width, c.height), (5472, 3648));
        assert_eq!(c.k1, 0.009);
        b[12] = 4;
        assert!(matches!(parse_cameras(&b), Err(Error::Lens)));
    }
    #[test]
    fn bilinear_sampling_uses_actual_source_pixels() {
        let im = Decoded {
            width: 2,
            height: 2,
            rgb: vec![0, 0, 0, 100, 20, 0, 200, 40, 0, 100, 60, 0],
        };
        assert_eq!(sample(&im, 0.5, 0.5), Some([100, 30, 0]));
        assert!(sample(&im, -0.1, 0.).is_none());
    }
}
