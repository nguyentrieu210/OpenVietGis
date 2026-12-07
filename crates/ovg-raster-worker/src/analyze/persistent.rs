//! Stored raster computation and COG/XYZ artifact generation for E09.
//! Bounded blocks, existing CRS/band readers, no interpreter or network inputs.
use super::{
    grid_input, reference, terrain, vector, warp_grid,
    zonal::{clip_window, pairwise_sum},
    Input, Result, NODATA,
};
use gdal::{
    raster::{Buffer, ColorInterpretation, RasterCreationOptions},
    spatial_ref::{AxisMappingStrategy, CoordTransform},
    Dataset, DriverManager,
};
use ovg_terrain::volume::Volume;
use serde_json::{json, Value};
use std::{
    ffi::CString,
    path::{Path, PathBuf},
    ptr,
    time::{Duration, Instant},
};

mod formula;
use formula::Formula;

const MAX_PIXELS: usize = 20_000_000;
const MIB: usize = 1024 * 1024;
const WORLD: f64 = crate::WORLD;
const TILE: usize = 256;
const BLOCK: usize = 512;
// A 20 million pixel raster needs about 400-600 tiles up to its native zoom.
const MAX_TILES: usize = 1024;
// The 55 s CPU limit and the API's 65 s timeout were sized for 192 tiles: more are made only
// while the single-threaded job is under 50 s, so a slow job keeps a lower maxzoom instead of
// timing out.
const SIZED_TILES: usize = 192;
const TILE_BUDGET: Duration = Duration::from_secs(50);
const RESAMPLING: [&str; 7] = [
    "near",
    "bilinear",
    "cubic",
    "cubicspline",
    "lanczos",
    "average",
    "mode",
];

fn open(path: &Path) -> Result<Input> {
    Input::open_with_limits(path, 64 * MIB as u64, MAX_PIXELS, "20,000,000")
}

/// Pixels of a brokered level whose Float32 grid and overviews (4/3) stay within the 64 MiB
/// COG limit even when incompressible: 12,582,912 for one band, 4,194,304 for RGB.
fn brokered_pixels(method: &str) -> usize {
    let bands = if method == "rgb" { 3 } else { 1 };
    (64 * MIB * 3 / (4 * 4 * bands)).min(MAX_PIXELS)
}

pub(super) fn physical(input: &Input, index: usize) -> Result<Dataset> {
    let (w, h) = input.ds.raster_size();
    let mut out =
        DriverManager::get_driver_by_name("MEM")?.create_with_band_type::<f32, _>("", w, h, 1)?;
    out.set_geo_transform(&input.geo)?;
    out.set_spatial_ref(&input.srs)?;
    let mut band = out.rasterband(1)?;
    band.set_no_data_value(Some(NODATA as f64))?;
    for y in (0..h).step_by(BLOCK) {
        for x in (0..w).step_by(BLOCK) {
            let size = ((w - x).min(BLOCK), (h - y).min(BLOCK));
            let (v, good) = read(input, index, x, y, size)?;
            let pixels = v
                .into_iter()
                .zip(good)
                .map(|(v, ok)| {
                    if ok && v.abs() <= f32::MAX as f64 && v != NODATA as f64 {
                        v as f32
                    } else {
                        NODATA
                    }
                })
                .collect();
            band.write(
                (x as isize, y as isize),
                size,
                &mut Buffer::new(size, pixels),
            )?;
        }
    }
    Ok(out)
}

/// Mosaic or resample band `a` (and `b` of `second`) to a Float32 grid; reproject every band
/// into `root`/native.tif, keeping band types and NoData.
fn prepare(
    input: Input,
    second: Option<&Path>,
    method: &str,
    a: usize,
    b: usize,
    cfg: &Value,
    root: &Path,
) -> Result<Input> {
    let (ow, oh) = input.ds.raster_size();
    let geo = input.geo;
    let (mut left, mut top) = (geo[0], geo[3]);
    let (mut right, mut bottom) = (left + ow as f64 * geo[1], top + oh as f64 * geo[5]);
    let (mut target, mut epsg) = (input.srs.clone(), input.epsg);
    let (w, h, alg, other) = if method == "reproject" {
        let params = &cfg["params"];
        let alg = params["resampling"]
            .as_str()
            .filter(|v| RESAMPLING.contains(v))
            .ok_or("Unsupported resampling method")?;
        let code = params["epsg"]
            .as_u64()
            .and_then(|c| u32::try_from(c).ok())
            .ok_or("Choose a target EPSG code")?;
        target = reference(code).map_err(|_| "Unknown EPSG code")?;
        if !(target.is_projected() || target.is_geographic()) {
            return Err("Target must be a projected or geographic CRS".into());
        }
        epsg = code as i32;
        // GDAL suggests the target extent and a square resolution that keeps the detail.
        let wkt = CString::new(target.to_wkt()?)?;
        let raw = unsafe {
            gdal_sys::GDALAutoCreateWarpedVRT(
                input.ds.c_dataset(),
                ptr::null(),
                wkt.as_ptr(),
                gdal_sys::GDALResampleAlg::GRA_NearestNeighbour,
                0.,
                ptr::null(),
            )
        };
        if raw.is_null() {
            return Err("Raster cannot be projected to the target CRS".into());
        }
        let vrt = unsafe { Dataset::from_c_dataset(raw) };
        let g = vrt.geo_transform()?;
        let (w, h) = vrt.raster_size();
        (left, top) = (g[0], g[3]);
        (right, bottom) = (left + w as f64 * g[1], top + h as f64 * g[5]);
        if ![left, top, right, bottom].iter().all(|v| v.is_finite()) || g[2] != 0. || g[4] != 0. {
            return Err("Raster cannot be projected to the target CRS".into());
        }
        (w, h, alg, None)
    } else if method == "resample" {
        let factor = cfg["factor"]
            .as_f64()
            .filter(|v| (0.1..=10.).contains(v))
            .ok_or("Invalid resampling factor or algorithm")?;
        let alg = cfg["resampling"]
            .as_str()
            .filter(|v| matches!(*v, "near" | "bilinear"))
            .ok_or("Invalid resampling factor or algorithm")?;
        (
            ((ow as f64 * factor).round_ties_even() as usize).max(1),
            ((oh as f64 * factor).round_ties_even() as usize).max(1),
            alg,
            None,
        )
    } else {
        let second = open(second.ok_or("Mosaic requires a second raster")?)?;
        let close = |x: f64, y: f64| (x - y).abs() <= 1e-12 + 1e-8 * y.abs();
        if input.srs != second.srs || !close(geo[1], second.geo[1]) || !close(geo[5], second.geo[5])
        {
            return Err("Mosaic requires matching CRS and pixel size".into());
        }
        let ox = (second.geo[0] - left) / geo[1];
        let oy = (second.geo[3] - top) / geo[5];
        if !ox.is_finite()
            || !oy.is_finite()
            || (ox - ox.round_ties_even()).abs() > 1e-6
            || (oy - oy.round_ties_even()).abs() > 1e-6
        {
            return Err("Mosaic requires aligned pixel origins".into());
        }
        let (ox, oy) = (ox.round_ties_even(), oy.round_ties_even());
        let (sw, sh) = second.ds.raster_size();
        let (x0, y0) = (ox.min(0.), oy.min(0.));
        let (x1, y1) = (
            (ow as f64).max(ox + sw as f64),
            (oh as f64).max(oy + sh as f64),
        );
        if (x1 - x0) * (y1 - y0) > MAX_PIXELS as f64 {
            return Err("Result exceeds 20 million pixels".into());
        }
        right = left + x1 * geo[1];
        bottom = top + y1 * geo[5];
        left += x0 * geo[1];
        top += y0 * geo[5];
        ((x1 - x0) as usize, (y1 - y0) as usize, "near", Some(second))
    };
    if w.saturating_mul(h) > MAX_PIXELS {
        return Err("Result exceeds 20 million pixels".into());
    }
    let reproject = method == "reproject";
    let first = (!reproject).then(|| physical(&input, a)).transpose()?;
    let second = other.as_ref().map(|v| physical(v, b)).transpose()?;
    let mut sources = vec![first.as_ref().unwrap_or(&input.ds)];
    if let Some(v) = &second {
        sources.push(v);
    }
    let native = reproject
        .then(|| output_path(root, "native.tif"))
        .transpose()?;
    let ds = warp_grid(
        &sources,
        [left, bottom, right, top],
        (w, h),
        &target.to_wkt()?,
        alg,
        native.as_deref(),
    )?;
    let geo = ds.geo_transform()?;
    let mut srs = ds.spatial_ref()?;
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    target.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    if srs != target {
        return Err("Raster grid processing failed".into());
    }
    Ok(Input { ds, geo, srs, epsg })
}

fn read(
    input: &Input,
    index: usize,
    x: usize,
    y: usize,
    size: (usize, usize),
) -> Result<(Vec<f64>, Vec<bool>)> {
    input.band_window(
        index,
        (x as isize, y as isize),
        size,
        "Complex bands unsupported",
    )
}

fn aligned(input: &Input, other: Option<&Path>) -> Result<Option<Input>> {
    let other = other.map(open).transpose()?;
    if other.as_ref().is_some_and(|s| !input.same_grid(s)) {
        return Err("Bands require identical grid and CRS".into());
    }
    Ok(other)
}

/// Horn derivative or curvature of one block, read with a one-cell halo so block edges match
/// a whole-raster calculation. Raster edges are NoData.
#[allow(clippy::too_many_arguments)]
fn terrain(
    input: &Input,
    index: usize,
    method: &str,
    x: usize,
    y: usize,
    size: (usize, usize),
    cell: (f64, f64),
    sun: (f64, f64),
) -> Result<(Vec<f64>, Vec<bool>)> {
    let (w, h) = input.ds.raster_size();
    let (x0, y0) = (x.saturating_sub(1), y.saturating_sub(1));
    let (x1, y1) = ((x + size.0 + 1).min(w), (y + size.1 + 1).min(h));
    let ww = x1 - x0;
    let (v, good) = read(input, index, x0, y0, (ww, y1 - y0))?;
    let z: Vec<f32> = v
        .into_iter()
        .zip(good)
        .map(|(v, ok)| {
            if ok && v.abs() <= f32::MAX as f64 {
                v as f32
            } else {
                f32::NAN
            }
        })
        .collect();
    let q = terrain::derivative(method, &z, ww, cell, sun)?;
    let mut values = Vec::with_capacity(size.0 * size.1);
    for row in y - y0..y - y0 + size.1 {
        let start = row * ww + x - x0;
        values.extend(q[start..start + size.0].iter().map(|&v| f64::from(v)));
    }
    let mask = values.iter().map(|v| v.is_finite()).collect();
    Ok((values, mask))
}

/// Reclassification table: `[min, max, value]` rows, `min <= x < max`, first match wins.
fn classes(params: &Value) -> Result<Vec<[f64; 3]>> {
    params
        .get("classes")
        .and_then(Value::as_array)
        .filter(|rows| (1..=64).contains(&rows.len()))
        .ok_or("Provide 1–64 reclassification rows")?
        .iter()
        .map(|row| {
            let r = row.as_array().filter(|r| r.len() == 3);
            let n = |i: usize| r.and_then(|r| r[i].as_f64());
            match (n(0), n(1), n(2)) {
                (Some(lo), Some(hi), Some(v)) if lo < hi && v.abs() <= f32::MAX as f64 => {
                    Ok([lo, hi, v])
                }
                _ => Err("Each row needs min < max and a new value".into()),
            }
        })
        .collect()
}

struct Stats {
    count: Vec<usize>,
    total: Vec<f64>,
    sq: Vec<f64>,
    lo: Vec<f64>,
    hi: Vec<f64>,
}
impl Stats {
    fn new(n: usize) -> Self {
        Self {
            count: vec![0; n],
            total: vec![0.; n],
            sq: vec![0.; n],
            lo: vec![f64::INFINITY; n],
            hi: vec![f64::NEG_INFINITY; n],
        }
    }
    /// Adds the valid `values` of channel `i`.
    fn push(&mut self, i: usize, values: &mut [f64]) {
        self.count[i] += values.len();
        for &v in values.iter() {
            self.lo[i] = self.lo[i].min(v);
            self.hi[i] = self.hi[i].max(v);
        }
        self.total[i] += pairwise_sum(values);
        for v in values.iter_mut() {
            *v *= *v;
        }
        self.sq[i] += pairwise_sum(values);
    }
    fn value(&self, i: usize, pixels: usize) -> Value {
        let count = self.count[i];
        let mean = self.total[i] / count as f64;
        let std = (self.sq[i] / count as f64 - mean * mean).max(0.).sqrt();
        json!({"valid":count,"nodata":pixels-count,"min":self.lo[i],"max":self.hi[i],"mean":mean,"std":std})
    }
}

fn output_path(root: &Path, name: &str) -> Result<PathBuf> {
    let p = root.join(name);
    if p.exists() || std::fs::symlink_metadata(&p).is_ok() {
        return Err("Output must be a new staged file".into());
    }
    Ok(p)
}

fn bounds(source: &Dataset) -> Result<([f64; 4], f64)> {
    let wkt = CString::new(reference(3857)?.to_wkt()?)?;
    // VRT borrows source until the local dataset is dropped.
    let raw = unsafe {
        gdal_sys::GDALAutoCreateWarpedVRT(
            source.c_dataset(),
            ptr::null(),
            wkt.as_ptr(),
            gdal_sys::GDALResampleAlg::GRA_NearestNeighbour,
            0.,
            ptr::null_mut(),
        )
    };
    if raw.is_null() {
        return Err("Extent outside Web Mercator".into());
    }
    let vrt = unsafe { Dataset::from_c_dataset(raw) };
    let g = vrt.geo_transform()?;
    let (w, h) = vrt.raster_size();
    let bounds = [g[0], g[3] + h as f64 * g[5], g[0] + w as f64 * g[1], g[3]];
    let res = g[1].abs().max(g[5].abs());
    if !bounds
        .iter()
        .all(|v| v.is_finite() && v.abs() <= WORLD + 0.001)
        || bounds[0] >= bounds[2]
        || bounds[1] >= bounds[3]
        || !res.is_finite()
        || res <= 0.
    {
        return Err("Extent outside Web Mercator".into());
    }
    Ok((bounds, res))
}

fn tile_range(b: [f64; 4], z: usize) -> [usize; 4] {
    let n = 1usize << z;
    let step = 2. * WORLD / n as f64;
    let clamp = |v: f64| v.max(0.).min((n - 1) as f64) as usize;
    [
        clamp(((b[0] + WORLD) / step).floor()),
        clamp(((b[2] + WORLD) / step).ceil() - 1.),
        clamp(((WORLD - b[3]) / step).floor()),
        clamp(((WORLD - b[1]) / step).ceil() - 1.),
    ]
}

fn legend(method: &str, stats: &Stats) -> [f64; 2] {
    let (lo, hi) = (stats.lo[0], stats.hi[0]);
    let mut v = match method {
        "ndvi" | "ndwi" | "ndbi" => [-1., 1.],
        "hillshade" | "rgb" => [0., 255.],
        "change" | "cut_fill" | "curvature" => {
            let m = lo.abs().max(hi.abs()).max(1e-9);
            [-m, m]
        }
        "slope" => [0., 90.],
        "aspect" => [0., 360.],
        "viewshed" => [0., 1.],
        "flow_direction" => [0., 128.],
        _ => [lo, hi],
    };
    if v[1] <= v[0] {
        v[1] = v[0] + 1.;
    }
    v
}

fn fraction(q: f32, lo: f64, hi: f64) -> (f64, bool) {
    let span = hi - lo;
    if span > f32::MAX as f64 {
        ((((q - lo as f32) as f64) / span).clamp(0., 1.), true)
    } else {
        (((q - lo as f32) / span as f32).clamp(0., 1.) as f64, false)
    }
}

fn colorize(grid: &Dataset, method: &str, range: [f64; 2], stats: &Stats) -> Result<[Vec<u8>; 4]> {
    let rgb = method == "rgb";
    let mut values = Vec::new();
    for i in 1..=if rgb { 3 } else { 1 } {
        values.push(grid.rasterband(i)?.read_band_as::<f32>()?);
    }
    let n = TILE * TILE;
    let mut result: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::with_capacity(n));
    let ramp = match method {
        "ndvi" => Some([[165., 42., 42.], [252., 242., 161.], [24., 134., 65.]]),
        "ndwi" | "ndbi" => Some([[193., 76., 49.], [244., 244., 232.], [30., 102., 174.]]),
        "change" | "cut_fill" | "curvature" => {
            Some([[185., 45., 55.], [246., 245., 237.], [26., 128., 75.]])
        }
        _ => None,
    };
    for i in 0..n {
        let good = values
            .iter()
            .all(|v| v.data()[i].is_finite() && v.data()[i] != NODATA);
        if rgb {
            for k in 0..3 {
                let lo = stats.lo[k];
                let hi = stats.hi[k];
                let v = if hi <= lo {
                    128
                } else if !good {
                    0
                } else {
                    let (f, wide) = fraction(values[k].data()[i], lo, hi);
                    if wide {
                        (f * 255.) as u8
                    } else {
                        (f as f32 * 255.) as u8
                    }
                };
                result[k].push(v);
            }
        } else {
            let (f, wide) = if good {
                fraction(values[0].data()[i], range[0], range[1])
            } else {
                (0., false)
            };
            for k in 0..3 {
                let v = if let Some(ramp) = ramp {
                    let (a, b, delta) = if f <= 0.5 {
                        (ramp[0][k], ramp[1][k], f)
                    } else {
                        (ramp[1][k], ramp[2][k], f - 0.5)
                    };
                    (a + (b - a) * 2. * delta) as u8
                } else if wide {
                    (f * 255.) as u8
                } else {
                    (f as f32 * 255.) as u8
                };
                result[k].push(v);
            }
        }
        result[3].push(if good { 255 } else { 0 });
    }
    Ok(result)
}

/// COG and PNG tiles to the native zoom, at most `MAX_TILES`. Past the `SIZED_TILES` the CPU
/// limit was sized for, tiles are made only before `deadline`; a zoom cut short is dropped.
fn pyramid(
    source: &Dataset,
    root: &Path,
    method: &str,
    stats: &Stats,
    range: [f64; 2],
    deadline: Instant,
) -> Result<([f64; 4], usize, Vec<[usize; 3]>)> {
    let (bounds, res) = bounds(source)?;
    let native_zoom = (2. * WORLD / (256. * res)).log2().ceil().clamp(0., 20.) as usize;
    let mut ranges = Vec::new();
    let mut count = 0;
    for z in 0..=native_zoom {
        let [x0, x1, y0, y1] = tile_range(bounds, z);
        let n = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
        if count + n > MAX_TILES {
            break;
        }
        ranges.push((z, x0, x1, y0, y1));
        count += n;
    }
    let mut maxzoom = ranges.first().ok_or("Invalid raster tile manifest")?.0;
    let cog = output_path(root, "result.tif")?;
    source
        .create_copy(
            &DriverManager::get_driver_by_name("COG")?,
            &cog,
            &RasterCreationOptions::from_iter([
                "COMPRESS=DEFLATE",
                "PREDICTOR=YES",
                "BLOCKSIZE=256",
                "OVERVIEWS=AUTO",
                "RESAMPLING=NEAREST",
                "NUM_THREADS=1",
            ]),
        )?
        .close()?;
    let mut size = std::fs::metadata(&cog)?.len() as usize;
    if size > 64 * MIB {
        return Err("Output GeoTIFF exceeds 64 MiB".into());
    }
    // Tiles read the COG so low zooms use its overviews instead of every source pixel.
    let overviews = Dataset::open(&cog)?;
    let mut files = Vec::with_capacity(count);
    let mem = DriverManager::get_driver_by_name("MEM")?;
    let png = DriverManager::get_driver_by_name("PNG")?;
    'zooms: for (z, x0, x1, y0, y1) in ranges {
        let step = 2. * WORLD / (1usize << z) as f64;
        let level = files.len();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if files.len() >= SIZED_TILES && Instant::now() > deadline {
                    files.truncate(level);
                    break 'zooms;
                }
                let b = [
                    -WORLD + x as f64 * step,
                    WORLD - (y + 1) as f64 * step,
                    -WORLD + (x + 1) as f64 * step,
                    WORLD - y as f64 * step,
                ];
                let grid = warp_grid(&[&overviews], b, (TILE, TILE), "EPSG:3857", "near", None)?;
                let rgba = colorize(&grid, method, range, stats)?;
                let image = mem.create_with_band_type::<u8, _>("", TILE, TILE, 4)?;
                for (i, (data, interp)) in rgba
                    .into_iter()
                    .zip([
                        ColorInterpretation::RedBand,
                        ColorInterpretation::GreenBand,
                        ColorInterpretation::BlueBand,
                        ColorInterpretation::AlphaBand,
                    ])
                    .enumerate()
                {
                    let mut band = image.rasterband(i + 1)?;
                    band.write((0, 0), (TILE, TILE), &mut Buffer::new((TILE, TILE), data))?;
                    band.set_color_interpretation(interp)?;
                }
                let path = output_path(root, &format!("{z}-{x}-{y}.png"))?;
                image
                    .create_copy(&png, &path, &Default::default())?
                    .close()?;
                size += std::fs::metadata(&path)?.len() as usize;
                if size > 128 * MIB {
                    return Err("Raster and tiles exceed 128 MiB".into());
                }
                files.push([z, x, y]);
            }
        }
        maxzoom = z;
    }
    let mut xs = [bounds[0], bounds[2]];
    let mut ys = [bounds[1], bounds[3]];
    CoordTransform::new(&reference(3857)?, &reference(4326)?)?.transform_coords(
        &mut xs,
        &mut ys,
        &mut [],
    )?;
    Ok(([xs[0], ys[0], xs[1], ys[1]], maxzoom, files))
}

pub(crate) fn store(
    source: &Path,
    second: Option<&Path>,
    method: &str,
    mut a: usize,
    b: usize,
    root: &Path,
    config: &Path,
) -> Result<Value> {
    let deadline = Instant::now() + TILE_BUDGET;
    if !std::fs::symlink_metadata(root)?.is_dir() {
        return Err("Invalid raster workspace".into());
    }
    let cfg_meta = std::fs::symlink_metadata(config)?;
    // Point clouds and vector layers for interpolate/rasterize travel in the parameters.
    if !cfg_meta.is_file() || cfg_meta.len() > 16 * MIB as u64 {
        return Err("Invalid raster parameters".into());
    }
    let cfg: Value =
        serde_json::from_slice(&std::fs::read(config)?).map_err(|_| "Invalid raster parameters")?;
    if !matches!(
        method,
        "band"
            | "ndvi"
            | "ndwi"
            | "ndbi"
            | "hillshade"
            | "calculator"
            | "change"
            | "rgb"
            | "clip"
            | "slope"
            | "aspect"
            | "curvature"
            | "mosaic"
            | "resample"
            | "reproject"
            | "viewshed"
            | "flow_direction"
            | "flow_accumulation"
            | "watershed"
            | "cut_fill"
            | "interpolate"
            | "rasterize"
            | "reclassify"
    ) {
        return Err("Unsupported operation".into());
    }
    let params = &cfg["params"];
    let mut details = json!({});
    let mut input = match method {
        "interpolate" => vector::interpolate(params)?,
        "rasterize" => vector::rasterize(params)?,
        _ if crate::broker::is_source(source) => {
            Input::open_level(source, brokered_pixels(method))?
        }
        _ => open(source)?,
    };
    if matches!(method, "interpolate" | "rasterize") {
        a = 1;
    }
    let mut second = second;
    if matches!(method, "mosaic" | "resample" | "reproject") {
        if method == "reproject" {
            details = json!({"source_epsg":input.epsg,"resampling":params["resampling"]});
        }
        input = prepare(input, second, method, a, b, &cfg, root)?;
        if method == "reproject" {
            return reprojected(input, root, details, deadline);
        }
        a = 1;
        second = None;
    }
    if matches!(
        method,
        "viewshed" | "flow_direction" | "flow_accumulation" | "watershed"
    ) {
        let (geo, size, values) = if method == "viewshed" {
            details = json!({"observer":params["observer"],"observer_height":params["observer_height"],
                "target_height":params["target_height"],"max_distance":params["max_distance"]});
            terrain::viewshed(&input, a, &physical(&input, a)?, params)?
        } else {
            details = json!({"pour_point":params["pour_point"]});
            let values = terrain::flow(&input, a, method, params)?;
            (input.geo, input.ds.raster_size(), values)
        };
        input = grid_input(input.srs.clone(), input.epsg, geo, size, values)?;
        a = 1;
    }
    let index = matches!(method, "ndvi" | "ndwi" | "ndbi");
    let rgb = method == "rgb";
    let terrain_method = matches!(method, "hillshade" | "slope" | "aspect" | "curvature");
    let mut sun = (315., 45.);
    if method == "hillshade" {
        sun = terrain::sun(params)?;
        details = json!({"azimuth":sun.0,"altitude":sun.1});
    }
    let cut_fill = method == "cut_fill";
    let level = if cut_fill && second.is_none() {
        Some(super::param(params, "level", -12_000.0..=12_000.0, None)?)
    } else {
        None
    };
    let deadband = super::param(params, "deadband_m", 0.0..=100.0, Some(0.))?;
    let classes = if method == "reclassify" {
        let rows = classes(params)?;
        details = json!({"classes":rows});
        Some(rows)
    } else {
        None
    };
    if method == "interpolate" {
        details = json!({"algorithm":params["algorithm"],"points":params["points"].as_array().map_or(0, Vec::len)});
    } else if method == "rasterize" {
        details = json!({"field":params["field"],"features":params["features"].as_array().map_or(0, Vec::len)});
    }
    let sentinel = cfg
        .get("sentinel_baseline")
        .filter(|v| !v.is_null())
        .map(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
                .filter(|v| v.is_finite())
                .ok_or("Invalid Sentinel baseline")
        })
        .transpose()?;
    if sentinel.is_some()
        && (!index || input.ds.raster_count() != 3 || second.is_some() || a != 1 || b != 2)
    {
        return Err("Sentinel crop must contain A, B and SCL bands".into());
    }
    let formula = if method == "calculator" {
        Some(Formula::compile(
            cfg["formula"]
                .as_str()
                .ok_or("Formula must be 1–200 characters")?,
        )?)
    } else {
        None
    };
    let uses_b = index
        || rgb
        || method == "change"
        || (cut_fill && level.is_none())
        || formula.as_ref().is_some_and(|f| f.uses_b);
    let other = if method == "calculator" && !uses_b {
        None
    } else {
        aligned(&input, second)?
    };
    let third = cfg["third"].as_str().filter(|v| *v != "-").map(Path::new);
    let third = aligned(&input, third)?;
    let c = cfg["band_c"].as_u64().unwrap_or(3) as usize;
    let (mut w, mut h) = input.ds.raster_size();
    let mut geo = input.geo;
    let (mut ox, mut oy) = (0, 0);
    let crop = if method == "clip" {
        let window = clip_window(&input, &cfg["clip"])?.ok_or("Clip does not intersect raster")?;
        (ox, oy) = window.offset;
        (w, h) = window.size;
        geo[0] += ox as f64 * geo[1];
        geo[3] += oy as f64 * geo[5];
        Some(window.mask(&input)?)
    } else {
        None
    };
    let cell = if terrain_method || cut_fill {
        let check = if matches!(method, "hillshade" | "aspect") {
            terrain::metric_cell
        } else {
            terrain::ground_cell
        };
        check(
            &input,
            "Terrain analysis requires projected metre DEM (at least 3×3)",
        )?
    } else {
        (geo[1], geo[5].abs())
    };
    let mut volume = Volume::new(cell.0 * cell.1, deadband);
    let n = if rgb { 3 } else { 1 };
    let native = output_path(root, "native.tif")?;
    let mut out = DriverManager::get_driver_by_name("GTiff")?
        .create_with_band_type_with_options::<f32, _>(
            &native,
            w,
            h,
            n,
            &RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE", "PREDICTOR=3"]),
        )?;
    out.set_geo_transform(&geo)?;
    out.set_spatial_ref(&input.srs)?;
    for i in 0..n {
        let mut band = out.rasterband(i + 1)?;
        band.set_no_data_value(Some(NODATA as f64))?;
        if rgb {
            band.set_color_interpretation(match i {
                0 => ColorInterpretation::RedBand,
                1 => ColorInterpretation::GreenBand,
                _ => ColorInterpretation::BlueBand,
            })?;
        }
    }
    let mut stats = Stats::new(n);
    for y in (0..h).step_by(BLOCK) {
        for x in (0..w).step_by(BLOCK) {
            let size = ((w - x).min(BLOCK), (h - y).min(BLOCK));
            let (mut v, mut good) = if terrain_method {
                terrain(&input, a, method, x, y, size, cell, sun)?
            } else {
                read(&input, a, x + ox, y + oy, size)?
            };
            let mut extra = Vec::new();
            if uses_b {
                let (mut other, ok) = read(other.as_ref().unwrap_or(&input), b, x, y, size)?;
                for (i, ok) in ok.into_iter().enumerate() {
                    good[i] &= ok;
                }
                if index {
                    if let Some(baseline) = sentinel {
                        let offset = if baseline >= 4. { 1000. } else { 0. };
                        let (scl, ok) = read(&input, 3, x, y, size)?;
                        for i in 0..v.len() {
                            good[i] &= ok[i]
                                && matches!(scl[i], 4. | 5. | 6.)
                                && v[i] > 0.
                                && other[i] > 0.;
                            v[i] = (v[i] - offset).max(0.);
                            other[i] = (other[i] - offset).max(0.);
                        }
                    }
                    for i in 0..v.len() {
                        let den = v[i] + other[i];
                        good[i] &= den.is_finite() && den.abs() > 1e-12;
                        v[i] = if good[i] { (v[i] - other[i]) / den } else { 0. };
                    }
                } else if method == "change" || cut_fill {
                    for i in 0..v.len() {
                        v[i] = other[i] - v[i];
                    }
                } else if rgb {
                    let (blue, ok) = read(third.as_ref().unwrap_or(&input), c, x, y, size)?;
                    for (i, ok) in ok.into_iter().enumerate() {
                        good[i] &= ok;
                    }
                    extra.push(other);
                    extra.push(blue);
                } else if let Some(formula) = &formula {
                    for i in 0..v.len() {
                        v[i] = formula.eval(v[i], other[i]);
                    }
                }
            } else if let Some(level) = level {
                for v in &mut v {
                    *v = level - *v;
                }
            } else if let Some(formula) = &formula {
                for v in &mut v {
                    *v = formula.eval(*v, 0.);
                }
            }
            if let Some(crop) = &crop {
                let mask = crop.rasterband(1)?.read_as::<u8>(
                    (x as isize, y as isize),
                    size,
                    size,
                    None,
                )?;
                for (i, &v) in mask.data().iter().enumerate() {
                    good[i] &= v != 0;
                }
            }
            if let Some(classes) = &classes {
                for (v, good) in v.iter_mut().zip(&mut good) {
                    match classes.iter().find(|c| c[0] <= *v && *v < c[1]) {
                        Some(c) => *v = c[2],
                        None => *good = false,
                    }
                }
            }
            let mut channels = vec![v];
            channels.extend(extra);
            for i in 0..good.len() {
                good[i] &= channels.iter().all(|v| {
                    v[i].is_finite()
                        && v[i].abs() <= f32::MAX as f64
                        && v[i] != NODATA as f64
                        && (v[i] as f32) != NODATA
                });
            }
            for (i, channel) in channels.into_iter().enumerate() {
                let mut selected = Vec::new();
                let pixels = channel
                    .into_iter()
                    .zip(&good)
                    .map(|(v, &ok)| {
                        if ok {
                            let q = v as f32;
                            selected.push(q as f64);
                            q
                        } else {
                            NODATA
                        }
                    })
                    .collect();
                if cut_fill {
                    for &d in &selected {
                        volume.add(d);
                    }
                }
                stats.push(i, &mut selected);
                out.rasterband(i + 1)?.write(
                    (x as isize, y as isize),
                    size,
                    &mut Buffer::new(size, pixels),
                )?;
            }
        }
    }
    if stats.count[0] == 0 {
        return Err("No valid pixels".into());
    }
    out.flush_cache()?;
    out.close()?;
    // Internal intermediate is local and produced by our bounded writer.
    let native = Dataset::open(&native)?;
    let legend = legend(method, &stats);
    let (bounds, maxzoom, tiles) = pyramid(&native, root, method, &stats, legend, deadline)?;
    let channels = (0..n).map(|i| stats.value(i, w * h)).collect::<Vec<_>>();
    if let Some(v) = cut_fill.then(|| volume.stats((w * h) as u64)).flatten() {
        details = json!({"level":level,"deadband_m":deadband,"volume":{
            "cut_m3":v.cut_m3,"fill_m3":v.fill_m3,"net_m3":v.net_m3,"valid_area_m2":v.valid_area_m2,
            "missing_area_m2":v.missing_area_m2,"unchanged_area_m2":v.unchanged_area_m2,
            "mean_delta_m":v.mean_delta_m,"min_delta_m":v.min_delta_m,"max_delta_m":v.max_delta_m}});
    }
    let mut out = json!({"width":w,"height":h,"bands":input.ds.raster_count(),"output_bands":n,"epsg":input.epsg,"method":method,
        "pixel_size":[geo[1],geo[5].abs()],"bounds":bounds,"stats":channels[0],"channels":channels,"legend":legend,"maxzoom":maxzoom,
        "tiles":tiles,"details":details});
    if cfg["pmtiles"] == true {
        out["pmtiles"] = webp_archive(root, &tiles, bounds, maxzoom)?;
    }
    Ok(out)
}

/// Lossless WebP copies of the pyramid in one PMTiles v3 archive, `tiles.pmtiles` (SPEC 103
/// FR-006). Null when this GDAL has no WebP driver: the PNG pyramid then stays the only one.
fn webp_archive(
    root: &Path,
    tiles: &[[usize; 3]],
    bounds: [f64; 4],
    maxzoom: usize,
) -> Result<Value> {
    let Ok(webp) = DriverManager::get_driver_by_name("WEBP") else {
        return Ok(Value::Null);
    };
    // Lossless keeps every pixel of the PNG tile; QUALITY is the encoder effort here.
    let options = RasterCreationOptions::from_iter(["LOSSLESS=TRUE", "QUALITY=1"]);
    let (mut packed, mut size) = (Vec::with_capacity(tiles.len()), 0);
    for &[z, x, y] in tiles {
        let png = root.join(format!("{z}-{x}-{y}.png"));
        let out = output_path(root, &format!("{z}-{x}-{y}.webp"))?;
        Dataset::open(&png)?
            .create_copy(&webp, &out, &options)?
            .close()?;
        let data = std::fs::read(&out)?;
        std::fs::remove_file(&out)?;
        size += data.len();
        if size > 128 * MIB {
            return Err("WebP tiles exceed 128 MiB".into());
        }
        packed.push((ovg_pmtiles::tile_id(z as u8, x as u32, y as u32)?, data));
    }
    let min_zoom = tiles.first().ok_or("Invalid raster tile manifest")?[0] as u8;
    let metadata = json!({"name":"OpenVietGIS raster","type":"overlay","format":"webp",
        "attribution":"OpenVietGIS","minzoom":min_zoom,"maxzoom":maxzoom,"bounds":bounds})
    .to_string();
    let set = ovg_pmtiles::Tileset {
        tile_type: ovg_pmtiles::WEBP,
        min_zoom,
        max_zoom: maxzoom as u8,
        bounds,
        metadata: &metadata,
    };
    let archive = ovg_pmtiles::write(&set, packed)?;
    std::fs::write(output_path(root, "tiles.pmtiles")?, &archive)?;
    Ok(
        json!({"format":"webp","bytes":archive.len(),"tiles":tiles.len(),
        "minzoom":min_zoom,"maxzoom":maxzoom}),
    )
}

/// Stats and tiles of a reprojected raster kept as warped: every band with its own type and
/// NoData. Three or more colour bands render as RGB, otherwise band 1 in grey.
fn reprojected(input: Input, root: &Path, details: Value, deadline: Instant) -> Result<Value> {
    let (w, h) = input.ds.raster_size();
    let n = input.ds.raster_count();
    let mut stats = Stats::new(n);
    let mut colour = 0;
    for i in 0..n {
        if input.ds.rasterband(i + 1)?.color_interpretation() != ColorInterpretation::AlphaBand {
            colour += 1;
        }
        for y in (0..h).step_by(BLOCK) {
            for x in (0..w).step_by(BLOCK) {
                let size = ((w - x).min(BLOCK), (h - y).min(BLOCK));
                let (v, good) = read(&input, i + 1, x, y, size)?;
                let mut valid: Vec<f64> = v
                    .into_iter()
                    .zip(good)
                    .filter_map(|(v, ok)| ok.then_some(v))
                    .collect();
                stats.push(i, &mut valid);
            }
        }
    }
    if stats.count[0] == 0 {
        return Err("No valid pixels".into());
    }
    let render = if colour >= 3 { "rgb" } else { "reproject" };
    let legend = legend(render, &stats);
    let (bounds, maxzoom, tiles) = pyramid(&input.ds, root, render, &stats, legend, deadline)?;
    let channels = (0..n).map(|i| stats.value(i, w * h)).collect::<Vec<_>>();
    Ok(
        json!({"width":w,"height":h,"bands":n,"output_bands":n,"epsg":input.epsg,"method":"reproject",
        "pixel_size":[input.geo[1],input.geo[5].abs()],"bounds":bounds,"stats":channels[0],"channels":channels,"legend":legend,"maxzoom":maxzoom,
        "tiles":tiles,"details":details}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_tiles_past_the_sized_count_drop_the_unfinished_zoom() {
        let root = tempfile::tempdir().unwrap();
        // 20 km by 2 m of 1 m cells needs about 300 tiles up to its native zoom 18.
        let mut ds = DriverManager::get_driver_by_name("MEM")
            .unwrap()
            .create_with_band_type::<f32, _>("", 20_000, 2, 1)
            .unwrap();
        ds.set_geo_transform(&[680000., 1., 0., 1200000., 0., -1.])
            .unwrap();
        ds.set_spatial_ref(&reference(32648).unwrap()).unwrap();
        ds.rasterband(1).unwrap().fill(5., None).unwrap();
        let mut stats = Stats::new(1);
        stats.push(0, &mut [5.]);
        let late = Instant::now();
        let (_, maxzoom, tiles) =
            pyramid(&ds, root.path(), "band", &stats, [5., 6.], late).unwrap();
        assert!(
            maxzoom < 18 && tiles.len() <= SIZED_TILES,
            "{maxzoom}: {}",
            tiles.len()
        );
        let (extent, _) = bounds(&ds).unwrap();
        for z in 0..=maxzoom {
            let [x0, x1, y0, y1] = tile_range(extent, z);
            let n = tiles.iter().filter(|t| t[0] == z).count();
            assert_eq!(n, (x1 - x0 + 1) * (y1 - y0 + 1), "zoom {z}");
        }
    }
}
