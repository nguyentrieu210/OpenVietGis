//! Bounded uploaded GeoTIFF analysis. Mirrors the existing E09 wire
//! contract without executing the Python raster worker. All inputs are local
//! staged TIFFs; CRS/grid validation precedes any calculation or output.
use super::{
    band_is_complex, crs, epsg_reference as reference, open_tiff, preview::percentile, Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use gdal::{
    raster::{Buffer, ColorInterpretation, GdalDataType, RasterCreationOptions},
    spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef},
    Dataset, DatasetOptions, DriverManager, GdalOpenFlags,
};
use serde_json::{json, Value};
use std::{ffi::CString, ops::RangeInclusive, path::Path, ptr};

const PIXELS: usize = 2_000_000;
const NODATA: f32 = -9999.;
const PREVIEW_SIDE: usize = 512;

mod persistent;
mod terrain;
mod vector;
mod zonal;
pub(super) use persistent::store;
pub(super) use zonal::zonal;

/// Number `key` of `params` within `range`, or `default` when absent or null.
fn param(
    params: &Value,
    key: &str,
    range: RangeInclusive<f64>,
    default: Option<f64>,
) -> Result<f64> {
    match params.get(key).filter(|v| !v.is_null()) {
        None => default.ok_or_else(|| format!("Parameter {key} is required").into()),
        Some(v) => v.as_f64().filter(|v| range.contains(v)).ok_or_else(|| {
            format!(
                "Parameter {key} must be between {} and {}",
                range.start(),
                range.end()
            )
            .into()
        }),
    }
}

/// A WGS84 `[longitude, latitude]` JSON pair.
fn lonlat(value: &Value) -> Option<[f64; 2]> {
    let a = value.as_array().filter(|a| a.len() == 2)?;
    let p = [a[0].as_f64()?, a[1].as_f64()?];
    (p[0].abs() <= 180. && p[1].abs() <= 90.).then_some(p)
}

/// Number of coordinate positions in a GeoJSON `coordinates` value.
fn positions(value: &Value) -> usize {
    match value.as_array() {
        Some(a) if a.first().is_some_and(Value::is_number) => 1,
        Some(a) => a.iter().map(positions).sum(),
        None => 0,
    }
}

/// Round every number to 7 decimals (1 cm in degrees) to bound GeoJSON size.
fn round_coords(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(round_coords),
        Value::Object(map) => map.values_mut().for_each(round_coords),
        Value::Number(n) => {
            if let Some(v) = n.as_f64().map(|v| (v * 1e7).round() / 1e7) {
                *value = json!(v);
            }
        }
        _ => {}
    }
}

/// Single-band Float32 MEM raster; NaN and other non-finite values become NoData.
fn grid_input(
    srs: SpatialRef,
    epsg: i32,
    geo: [f64; 6],
    size: (usize, usize),
    values: Vec<f32>,
) -> Result<Input> {
    let mut ds = DriverManager::get_driver_by_name("MEM")?
        .create_with_band_type::<f32, _>("", size.0, size.1, 1)?;
    ds.set_geo_transform(&geo)?;
    ds.set_spatial_ref(&srs)?;
    {
        let mut band = ds.rasterband(1)?;
        band.set_no_data_value(Some(NODATA as f64))?;
        let data = values
            .into_iter()
            .map(|v| if v.is_finite() { v } else { NODATA })
            .collect();
        band.write((0, 0), size, &mut Buffer::new(size, data))?;
    }
    Ok(Input { ds, geo, srs, epsg })
}

/// Profile, stream or polygon report on a stored raster band; `config` holds `params`.
pub(super) fn report(flag: &str, source: &Path, index: usize, config: &Path) -> Result<Value> {
    let input = Input::open_with_limits(source, 64 * 1024 * 1024, 20_000_000, "20,000,000")?;
    let meta = std::fs::symlink_metadata(config)?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err("Invalid report parameters".into());
    }
    let config: Value =
        serde_json::from_slice(&std::fs::read(config)?).map_err(|_| "Invalid report parameters")?;
    let params = &config["params"];
    match flag {
        "--profile" => terrain::profile(&input, index, params),
        "--streams" => terrain::streams(&input, index, params),
        "--polygonize" => vector::polygonize(&input, index),
        _ => Err("Unsupported operation".into()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Band,
    Ndvi,
    Ndwi,
    Ndbi,
    Hillshade,
}
impl Method {
    fn parse(value: &str) -> Result<Self> {
        Ok(match value {
            "band" => Self::Band,
            "ndvi" => Self::Ndvi,
            "ndwi" => Self::Ndwi,
            "ndbi" => Self::Ndbi,
            "hillshade" => Self::Hillshade,
            _ => return Err("Unsupported operation".into()),
        })
    }
    fn index(self) -> bool {
        matches!(self, Self::Ndvi | Self::Ndwi | Self::Ndbi)
    }
}

struct Input {
    ds: Dataset,
    geo: [f64; 6],
    srs: SpatialRef,
    epsg: i32,
}

impl Input {
    fn open(path: &Path) -> Result<Self> {
        Self::open_with_limits(path, 32 * 1024 * 1024, PIXELS, "2,000,000")
    }

    fn open_with_limits(path: &Path, bytes: u64, pixels: usize, pixel_label: &str) -> Result<Self> {
        Self::checked(open_tiff(path, bytes)?, pixels, pixel_label)
    }

    /// The finest level of a brokered cloud GeoTIFF (SPEC 103 FR-004) with at most `pixels`:
    /// its full resolution, else its first internal overview within the limit. GDAL reads only
    /// the IFDs and that level's tiles through the range broker.
    fn open_level(path: &Path, pixels: usize) -> Result<Self> {
        let open = |options: Option<&[&str]>| {
            Dataset::open_ex(
                path,
                DatasetOptions {
                    open_flags: GdalOpenFlags::GDAL_OF_RASTER,
                    allowed_drivers: Some(&["GTiff"]),
                    open_options: options,
                    ..Default::default()
                },
            )
        };
        let full = open(None)?;
        let (w, h) = full.raster_size();
        let level = if w.saturating_mul(h) <= pixels {
            None
        } else {
            let band = full.rasterband(1)?;
            let count = usize::try_from(band.overview_count()?).unwrap_or(0);
            let fits = |i: usize| {
                band.overview(i)
                    .is_ok_and(|o| o.size().0.saturating_mul(o.size().1) <= pixels)
            };
            Some(
                (0..count)
                    .find(|&i| fits(i))
                    .ok_or("GeoTIFFs this large need internal overviews (a COG) to be published")?,
            )
        };
        let ds = match level {
            None => full,
            Some(i) => {
                drop(full);
                open(Some(&[format!("OVERVIEW_LEVEL={i}").as_str()]))?
            }
        };
        let (pw, ph) = ds.raster_size();
        let label = pixels.to_string();
        let input = Self::checked(ds, pixels, &label)?;
        let _ = crate::broker::LEVEL.set(json!({
            "width": w, "height": h, "overview_level": level, "published_size": [pw, ph],
        }));
        Ok(input)
    }

    fn checked(ds: Dataset, pixels: usize, pixel_label: &str) -> Result<Self> {
        let (w, h) = ds.raster_size();
        if w == 0
            || h == 0
            || w.saturating_mul(h) > pixels
            || !(1..=16).contains(&ds.raster_count())
        {
            return Err(
                format!("GeoTIFF must have 1–16 bands and at most {pixel_label} pixels").into(),
            );
        }
        let geo = ds
            .geo_transform()
            .ok()
            .filter(|a| {
                a.iter().all(|v| v.is_finite())
                    && a[1] > 0.
                    && a[5] < 0.
                    && a[2] == 0.
                    && a[4] == 0.
            })
            .ok_or("North-up GeoTIFF with valid affine georeferencing required")?;
        let (srs, epsg) = crs(&ds)?;
        Ok(Self { ds, geo, srs, epsg })
    }

    fn same_grid(&self, other: &Self) -> bool {
        self.ds.raster_size() == other.ds.raster_size()
            && self.srs == other.srs
            && self
                .geo
                .iter()
                .zip(other.geo)
                .all(|(a, b)| (a - b).abs() <= 1e-8)
    }

    fn band(&self, index: usize) -> Result<(Vec<f64>, Vec<bool>)> {
        self.band_window(
            index,
            (0, 0),
            self.ds.raster_size(),
            "Complex-valued bands are unsupported",
        )
    }

    fn band_window(
        &self,
        index: usize,
        offset: (isize, isize),
        size: (usize, usize),
        complex_error: &str,
    ) -> Result<(Vec<f64>, Vec<bool>)> {
        if !(1..=self.ds.raster_count()).contains(&index) {
            return Err("Band index outside raster".into());
        }
        let band = self.ds.rasterband(index)?;
        if band_is_complex(&band) {
            return Err(complex_error.into());
        }
        let raw = band.read_as::<f64>(offset, size, size, None)?;
        let mask = band
            .open_mask_band()?
            .read_as::<u8>(offset, size, size, None)?;
        let (scale, offset, nodata) = (
            band.scale().unwrap_or(1.),
            band.offset().unwrap_or(0.),
            band.no_data_value(),
        );
        let mut values = Vec::with_capacity(raw.data().len());
        let mut valid = Vec::with_capacity(raw.data().len());
        for (&r, &m) in raw.data().iter().zip(mask.data()) {
            let v = r * scale + offset;
            valid.push(r.is_finite() && m != 0 && nodata != Some(r) && v.is_finite());
            values.push(v);
        }
        Ok((values, valid))
    }
}

/// Horn hillshade preview (sun 315°, 45°) of the whole band; invalid cells become false.
fn hillshade(input: &Input, x: &[f64], valid: &mut [bool]) -> Result<Vec<f64>> {
    let cell = terrain::metric_cell(
        input,
        "Hillshade requires a projected DEM in metres, at least 3×3",
    )?;
    let z: Vec<f32> = x
        .iter()
        .zip(valid.iter())
        .map(|(&v, &ok)| {
            if ok && v.abs() <= f32::MAX as f64 {
                v as f32
            } else {
                f32::NAN
            }
        })
        .collect();
    let w = input.ds.raster_size().0;
    let shade = terrain::derivative("hillshade", &z, w, cell, (315., 45.))?;
    for (ok, v) in valid.iter_mut().zip(&shade) {
        *ok &= v.is_finite();
    }
    Ok(shade.into_iter().map(f64::from).collect())
}

fn calculation(
    input: &Input,
    second: Option<&Path>,
    method: Method,
    a: usize,
    b: usize,
) -> Result<(Vec<f32>, Vec<f64>)> {
    let (mut x, mut valid) = input.band(a)?;
    if method.index() {
        let other = second.map(Input::open).transpose()?;
        if other.as_ref().is_some_and(|s| !input.same_grid(s)) {
            return Err("Bands must use the same CRS, extent, resolution and pixel grid".into());
        }
        let (y, v2) = other.as_ref().unwrap_or(input).band(b)?;
        for i in 0..x.len() {
            let total = x[i] + y[i];
            valid[i] &= v2[i] && total.is_finite() && total.abs() > 1e-12;
            x[i] = if valid[i] { (x[i] - y[i]) / total } else { 0. };
        }
    } else if method == Method::Hillshade {
        x = hillshade(input, &x, &mut valid)?;
    }
    let mut pixels = Vec::with_capacity(x.len());
    let mut samples = Vec::with_capacity(x.len());
    for (v, good) in x.into_iter().zip(valid) {
        if good && v.is_finite() && v.abs() <= f32::MAX as f64 && v != NODATA as f64 {
            let f = v as f32;
            // Legacy output uses -9999 as its Float32 sentinel. Never count
            // a value that rounds to that sentinel as a valid output sample.
            if f != NODATA {
                pixels.push(f);
                samples.push(f as f64);
                continue;
            }
        }
        pixels.push(NODATA);
    }
    if samples.is_empty() {
        return Err("No valid pixels after masking NoData and invalid values".into());
    }
    Ok((pixels, samples))
}

fn preview_bounds(source: &Dataset) -> Result<[f64; 4]> {
    let mercator = reference(3857)?;
    let wkt = CString::new(mercator.to_wkt()?)?;
    let raw = unsafe {
        gdal_sys::GDALAutoCreateWarpedVRT(
            source.c_dataset(),
            ptr::null(),
            wkt.as_ptr(),
            gdal_sys::GDALResampleAlg::GRA_NearestNeighbour,
            0.,
            ptr::null(),
        )
    };
    if raw.is_null() {
        return Err("Raster extent outside Web Mercator map domain".into());
    }
    let vrt = unsafe { Dataset::from_c_dataset(raw) };
    let geo = vrt.geo_transform()?;
    let (w, h) = vrt.raster_size();
    let bounds = [
        geo[0],
        geo[3] + h as f64 * geo[5],
        geo[0] + w as f64 * geo[1],
        geo[3],
    ];
    if !bounds
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 20_037_508.35)
        || bounds[0] >= bounds[2]
        || bounds[1] >= bounds[3]
    {
        return Err("Raster extent outside Web Mercator map domain".into());
    }
    Ok(bounds)
}

// One native GDAL Warp adapter for preview, resample, mosaic, reproject and tiles.
// All options are constructed by the caller from validated scalar values. Source NoData, masks
// and alpha bands mark empty cells. The result is a MEM Float32 grid with NoData -9999, or with
// `native` a tiled GTiff written there that keeps every band's type and NoData.
fn warp_grid(
    sources: &[&Dataset],
    bounds: [f64; 4],
    size: (usize, usize),
    target: &str,
    resampling: &str,
    native: Option<&Path>,
) -> Result<Dataset> {
    let mut args = vec!["-t_srs".into(), target.to_owned(), "-te".into()];
    args.extend(bounds.map(|x| x.to_string()));
    args.extend([
        "-ts".into(),
        size.0.to_string(),
        size.1.to_string(),
        "-r".into(),
        resampling.to_owned(),
    ]);
    let output = match native {
        None => "-of MEM -ot Float32 -dstnodata -9999",
        Some(_) => {
            // Cells outside the warped footprint must stay empty even without source NoData.
            let band = sources[0].rasterband(1)?;
            if band.no_data_value().is_some() {
                "-of GTiff -co TILED=YES -co COMPRESS=DEFLATE"
            } else if matches!(band.band_type(), GdalDataType::UInt8 | GdalDataType::UInt16) {
                // GDAL reads an 8 or 16-bit alpha band as the mask of the other bands.
                "-of GTiff -co TILED=YES -co COMPRESS=DEFLATE -dstalpha"
            } else {
                // shortcut: Int8 and 32/64-bit unsigned bands without NoData clamp -9999,
                // give them an alpha band when such rasters appear.
                "-of GTiff -co TILED=YES -co COMPRESS=DEFLATE -dstnodata -9999"
            }
        }
    };
    args.extend(output.split(' ').map(str::to_owned));
    let dest = CString::new(
        native
            .map_or(Some(""), Path::to_str)
            .ok_or("Invalid raster workspace")?,
    )?;
    let args = args
        .into_iter()
        .map(CString::new)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut argv = args
        .iter()
        .map(|a| a.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    argv.push(ptr::null_mut());
    let mut src = sources.iter().map(|s| s.c_dataset()).collect::<Vec<_>>();
    // SAFETY: the GDAL utility borrows source datasets and argument buffers synchronously.
    unsafe {
        let opts = gdal_sys::GDALWarpAppOptionsNew(argv.as_mut_ptr(), ptr::null_mut());
        if opts.is_null() {
            return Err("Raster grid processing failed".into());
        }
        let mut usage = 0;
        let raw = gdal_sys::GDALWarp(
            dest.as_ptr(),
            ptr::null_mut(),
            src.len() as i32,
            src.as_mut_ptr(),
            opts,
            &mut usage,
        );
        gdal_sys::GDALWarpAppOptionsFree(opts);
        if raw.is_null() {
            return Err("Raster grid processing failed".into());
        }
        let result = Dataset::from_c_dataset(raw);
        if usage != 0 || result.raster_size() != size {
            return Err("Raster grid processing failed".into());
        }
        Ok(result)
    }
}

fn preview_grid(source: &Dataset, bounds: [f64; 4]) -> Result<Dataset> {
    warp_grid(
        &[source],
        bounds,
        (PREVIEW_SIDE, PREVIEW_SIDE),
        "EPSG:3857",
        "near",
        None,
    )
    .map_err(|_| "Cannot render raster preview".into())
}

fn rgba(q: &[f32], method: Method, lo: f64, hi: f64) -> [Vec<u8>; 4] {
    let mut out = std::array::from_fn(|_| Vec::with_capacity(q.len()));
    let span = hi - lo;
    let ramp = if method == Method::Ndvi {
        [[165., 42., 42.], [252., 242., 161.], [24., 134., 65.]]
    } else {
        [[193., 76., 49.], [244., 244., 232.], [30., 102., 174.]]
    };
    for &value in q {
        let good = value.is_finite() && value != NODATA;
        // NumPy's Float32 array/scalar calculation stays Float32 for normal
        // display ranges. Use a wider divisor only when the span cannot fit.
        let (fraction, wide) = if !good {
            (0., false)
        } else if span > f32::MAX as f64 {
            ((((value - lo as f32) as f64) / span).clamp(0., 1.), true)
        } else {
            (
                ((value - lo as f32) / (span as f32)).clamp(0., 1.) as f64,
                false,
            )
        };
        for k in 0..3 {
            let color = if method.index() {
                let (a, b, delta) = if fraction <= 0.5 {
                    (ramp[0][k], ramp[1][k], fraction)
                } else {
                    (ramp[1][k], ramp[2][k], fraction - 0.5)
                };
                (a + (b - a) * 2. * delta) as u8
            } else if wide {
                (fraction * 255.) as u8
            } else {
                ((fraction as f32) * 255.) as u8
            };
            out[k].push(color);
        }
        out[3].push(if good { 255 } else { 0 });
    }
    out
}

fn png(source: &Dataset, bounds: [f64; 4], method: Method, lo: f64, hi: f64) -> Result<String> {
    let grid = preview_grid(source, bounds)?;
    let values = grid.rasterband(1)?.read_band_as::<f32>()?;
    let pixels = rgba(values.data(), method, lo, hi);
    let size = (PREVIEW_SIDE, PREVIEW_SIDE);
    let image = DriverManager::get_driver_by_name("MEM")?
        .create_with_band_type::<u8, _>("", size.0, size.1, 4)?;
    for (i, (data, interpretation)) in pixels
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
        band.write((0, 0), size, &mut Buffer::new(size, data))?;
        band.set_color_interpretation(interpretation)?;
    }
    let path = "/vsimem/analysis-result.png";
    image
        .create_copy(
            &DriverManager::get_driver_by_name("PNG")?,
            path,
            &Default::default(),
        )?
        .close()?;
    Ok(STANDARD.encode(gdal::vsi::get_vsi_mem_file_bytes_owned(path)?))
}

pub(super) fn analyze(
    source: &Path,
    second: Option<&Path>,
    method: &str,
    a: usize,
    b: usize,
    output: &Path,
) -> Result<Value> {
    let method = Method::parse(method)?;
    if second.is_some() && !method.index() {
        return Err("Second file is supported for index calculations only".into());
    }
    if output.exists() || std::fs::symlink_metadata(output).is_ok() {
        return Err("Output must be a new staged file".into());
    }
    let input = Input::open(source)?;
    let (w, h) = input.ds.raster_size();
    let (pixels, mut samples) = calculation(&input, second, method, a, b)?;
    // Statistics are over the exact stored Float32 values, not the pre-cast
    // doubles, as required by the existing response contract.
    let count = samples.len();
    let mean = samples.iter().sum::<f64>() / count as f64;
    let std = (samples.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count as f64).sqrt();
    samples.sort_unstable_by(f64::total_cmp);
    let stats = json!({"valid":count,"nodata":w*h-count,"min":samples[0],"max":samples[count-1],"mean":mean,"std":std});
    let (lo, mut hi) = if method.index() {
        (-1., 1.)
    } else if method == Method::Hillshade {
        (0., 255.)
    } else {
        (percentile(&samples, 0.02), percentile(&samples, 0.98))
    };
    if hi <= lo {
        hi = lo + 1.;
    }
    let options = RasterCreationOptions::from_iter(["COMPRESS=DEFLATE", "TILED=YES"]);
    let mut out = DriverManager::get_driver_by_name("GTiff")?
        .create_with_band_type_with_options::<f32, _>(output, w, h, 1, &options)?;
    out.set_geo_transform(&input.geo)?;
    out.set_spatial_ref(&input.srs)?;
    {
        let mut band = out.rasterband(1)?;
        band.set_no_data_value(Some(NODATA as f64))?;
        band.write((0, 0), (w, h), &mut Buffer::new((w, h), pixels))?;
    }
    out.flush_cache()?;
    let bounds = preview_bounds(&out)?;
    let image = png(&out, bounds, method, lo, hi)?;
    let [xmin, ymin, xmax, ymax] = bounds;
    let mut xs = [xmin, xmax, xmax, xmin];
    let mut ys = [ymax, ymax, ymin, ymin];
    CoordTransform::new(&reference(3857)?, &reference(4326)?)?.transform_coords(
        &mut xs,
        &mut ys,
        &mut [],
    )?;
    let corners = std::array::from_fn::<_, 4, _>(|i| [xs[i], ys[i]]);
    out.close()?;
    // Reopen the exact staged artifact before reporting success.
    let checked = open_tiff(output, 16 * 1024 * 1024)?;
    let mut srs = checked.spatial_ref()?;
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    if checked.raster_size() != (w, h)
        || checked.raster_count() != 1
        || srs != input.srs
        || checked.geo_transform()? != input.geo
        || checked.rasterband(1)?.no_data_value() != Some(NODATA as f64)
    {
        return Err("Raster output verification failed".into());
    }
    Ok(
        json!({"width":w,"height":h,"bands":input.ds.raster_count(),"epsg":input.epsg,
      "stats":stats,"legend":[lo,hi],"corners":corners,"png":image}),
    )
}

/// E09 stored-raster contour report. The Float32 physical band, NoData
/// convention, contour base, limits and WGS84 output match the legacy worker.
pub(super) fn contour(source: &Path, index: usize, interval: f64) -> Result<Value> {
    use gdal::vector::{LayerAccess, LayerOptions, OGRFieldType, OGRwkbGeometryType};

    if !interval.is_finite() || interval <= 0. {
        return Err("Contour interval must be positive".into());
    }
    let input = Input::open_with_limits(source, 64 * 1024 * 1024, 20_000_000, "20,000,000")?;
    let (w, h) = input.ds.raster_size();
    if w.saturating_mul(h) > 1_000_000 {
        return Err("Contour limited to 1 million pixels; resample first".into());
    }
    let (values, valid) = input.band(index)?;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let physical: Vec<f32> = values
        .into_iter()
        .zip(valid)
        .map(|(v, ok)| {
            let q = if ok && v.abs() <= f32::MAX as f64 && v != NODATA as f64 {
                v as f32
            } else {
                NODATA
            };
            if q != NODATA {
                lo = lo.min(q as f64);
                hi = hi.max(q as f64);
            }
            q
        })
        .collect();
    if !lo.is_finite() {
        return Err("No valid pixels".into());
    }
    if (hi - lo) / interval > 100. {
        return Err("Maximum 100 contour levels; increase interval".into());
    }
    if lo.abs().max(hi.abs()) / interval > 1e8 {
        return Err("Contour elevation/interval ratio too large".into());
    }

    // A memory raster holds at most one million physical Float32 pixels.
    let mut raster =
        DriverManager::get_driver_by_name("MEM")?.create_with_band_type::<f32, _>("", w, h, 1)?;
    raster.set_geo_transform(&input.geo)?;
    raster.set_spatial_ref(&input.srs)?;
    let mut band = raster.rasterband(1)?;
    band.set_no_data_value(Some(NODATA as f64))?;
    band.write((0, 0), (w, h), &mut Buffer::new((w, h), physical))?;
    let mut vector = DriverManager::get_driver_by_name("Memory")?.create_vector_only("")?;
    let mut layer = vector.create_layer(LayerOptions {
        name: "contours",
        srs: Some(&input.srs),
        ty: OGRwkbGeometryType::wkbLineString,
        options: None,
    })?;
    layer.create_defn_fields(&[("elevation", OGRFieldType::OFTReal)])?;
    // SAFETY: both GDAL handles are owned by live datasets throughout the
    // synchronous native call. No fixed levels or progress callbacks are used.
    let status = unsafe {
        gdal_sys::GDALContourGenerate(
            band.c_rasterband(),
            interval,
            0.,
            0,
            ptr::null_mut(),
            1,
            NODATA as f64,
            layer.c_layer(),
            -1,
            0,
            None,
            ptr::null_mut(),
        )
    };
    if status != gdal_sys::CPLErr::CE_None {
        return Err("Contour generation failed".into());
    }
    let transform = CoordTransform::new(&input.srs, &reference(4326)?)?;
    let mut vertices = 0usize;
    let mut features = Vec::new();
    for feature in layer.features() {
        let Some(geometry) = feature.geometry().filter(|g| !g.is_empty()) else {
            continue;
        };
        vertices += geometry.point_count();
        if vertices > 50_000 || features.len() >= 10_000 {
            return Err("Contour result too complex; increase interval or resample".into());
        }
        let geometry = geometry
            .transform(&transform)
            .map_err(|_| "Contour reprojection failed")?;
        let geometry: Value = serde_json::from_str(&geometry.json()?)?;
        let elevation = feature
            .field_as_double(0)?
            .ok_or("Missing contour elevation")?;
        if !elevation.is_finite() {
            return Err("Invalid contour elevation".into());
        }
        features.push(json!({
            "type": "Feature",
            "geometry": geometry,
            "properties": {"elevation": elevation}
        }));
    }
    Ok(json!({"method":"contour","geojson":{"type":"FeatureCollection","features":features}}))
}
