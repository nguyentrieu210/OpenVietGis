//! Bounded affine GCP fitting and GeoTIFF output, without an interpreter.
//! GDAL pixel corners, explicit supported CRS, same review/checksum contract.
use super::{open_tiff, preview, Result, WORLD};
use gdal::{
    raster::RasterCreationOptions,
    spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef},
    Dataset, DriverManager,
};
use serde_json::{json, Value};
use std::{ffi::CString, path::Path, ptr};

const MAX_OUTPUT: u64 = 32 * 1024 * 1024;
type Point = [f64; 2];
#[derive(Debug)]
struct Fit {
    geo: [f64; 6],
    native: [Point; 4],
    residuals: Vec<f64>,
    pixel_residuals: Vec<f64>,
}
fn bounds(epsg: i64) -> Result<Point> {
    match epsg {
        4326 => Ok([180., 85.05112878]),
        3857 => Ok([WORLD, WORLD]),
        _ => Err("Use 3–32 control points and EPSG:4326 or EPSG:3857".into()),
    }
}
fn inside(p: Point, b: Point) -> bool {
    p.into_iter()
        .zip(b)
        .all(|(v, l)| v.is_finite() && v.abs() <= l)
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}
fn fit(points: &Value, width: usize, height: usize, epsg: i64) -> Result<Fit> {
    let domain = bounds(epsg)?;
    let rows = points
        .as_array()
        .filter(|p| (3..=32).contains(&p.len()))
        .ok_or("Use 3–32 control points and EPSG:4326 or EPSG:3857")?;
    let mut controls = Vec::<[f64; 4]>::with_capacity(rows.len());
    for row in rows {
        let r = row
            .as_array()
            .filter(|r| r.len() == 4)
            .ok_or("Invalid control point")?;
        let mut p = [0.; 4];
        for (out, value) in p.iter_mut().zip(r) {
            *out = value
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or("Invalid control point")?;
        }
        if !(0.0..=width as f64).contains(&p[0])
            || !(0.0..=height as f64).contains(&p[1])
            || controls.iter().any(|q| q[..2] == p[..2])
        {
            return Err("Pixel coordinates must be unique and inside the raster".into());
        }
        if !inside([p[2], p[3]], domain) {
            return Err("Control point outside supported CRS domain".into());
        }
        controls.push(p);
    }
    let n = controls.len() as f64;
    let mut mean = [0.; 4];
    for p in &controls {
        for i in 0..4 {
            mean[i] += p[i]
        }
    }
    for m in &mut mean {
        *m /= n
    }
    let x: Vec<_> = controls
        .iter()
        .map(|p| (p[0] - mean[0]) / width as f64)
        .collect();
    let y: Vec<_> = controls
        .iter()
        .map(|p| (p[1] - mean[1]) / height as f64)
        .collect();
    // Normalized, centered design. Orthogonalize the two varying columns
    // instead of solving normal equations (which square the condition number).
    // The intercept column is orthogonal to both by construction.
    let r11 = norm(&x);
    if r11 <= 0.0 {
        return Err("Collinear or poorly distributed control points".into());
    }
    let q1: Vec<_> = x.iter().map(|v| v / r11).collect();
    let r12 = dot(&q1, &y);
    let orth: Vec<_> = y.iter().zip(&q1).map(|(v, q)| v - r12 * q).collect();
    let r22 = norm(&orth);
    // Singular values of the triangular two-column factor, without subtractive
    // cancellation for the smallest: sigma_min = abs(det R)/sigma_max.
    // Trace/determinant expression for a general 2x2 triangular R.
    let trace = r11 * r11 + r12 * r12 + r22 * r22;
    let determinant = r11 * r22;
    let largest = ((trace
        + (trace * trace - 4. * determinant * determinant)
            .max(0.)
            .sqrt())
        / 2.)
        .sqrt();
    let smallest = determinant / largest;
    if !smallest.is_finite() || smallest < largest.max(n.sqrt()) * 1e-6 || r22 <= 0. {
        return Err("Collinear or poorly distributed control points".into());
    }
    let q2: Vec<_> = orth.iter().map(|v| v / r22).collect();
    let mut slopes = [[0.; 2]; 2];
    for target in 0..2 {
        let rhs: Vec<_> = controls
            .iter()
            .map(|p| p[target + 2] - mean[target + 2])
            .collect();
        let b = dot(&q2, &rhs) / r22;
        let a = (dot(&q1, &rhs) - r12 * b) / r11;
        slopes[0][target] = a / width as f64;
        slopes[1][target] = b / height as f64;
    }
    let [a, c] = slopes[0];
    let [b, d] = slopes[1];
    let det = a * d - b * c;
    let trace = a * a + b * b + c * c + d * d;
    let max_sv = ((trace + (trace * trace - 4. * det * det).max(0.).sqrt()) / 2.).sqrt();
    let min_sv = det.abs() / max_sv;
    if ![a, b, c, d, min_sv, max_sv].iter().all(|v| v.is_finite())
        || min_sv <= max_sv * 1e-8
        || min_sv < 1e-12
    {
        return Err("Degenerate affine transform".into());
    }
    let origin = [
        mean[2] - mean[0] * a - mean[1] * b,
        mean[3] - mean[0] * c - mean[1] * d,
    ];
    let geo = [origin[0], a, b, origin[1], c, d];
    let forward = |p: Point| {
        [
            origin[0] + a * p[0] + b * p[1],
            origin[1] + c * p[0] + d * p[1],
        ]
    };
    let native = [
        [0., 0.],
        [width as f64, 0.],
        [width as f64, height as f64],
        [0., height as f64],
    ]
    .map(forward);
    if !native.iter().all(|p| inside(*p, domain)) {
        return Err("Raster footprint outside supported CRS domain".into());
    }
    let mut residuals = Vec::with_capacity(controls.len());
    let mut pixel_residuals = Vec::with_capacity(controls.len());
    for p in &controls {
        // Evaluate about the centroid to avoid cancellation of projected
        // coordinates when computing the residuals.
        let dx = (p[0] - mean[0]) * a + (p[1] - mean[1]) * b + mean[2] - p[2];
        let dy = (p[0] - mean[0]) * c + (p[1] - mean[1]) * d + mean[3] - p[3];
        residuals.push(dx.hypot(dy));
        pixel_residuals.push(((d * dx - b * dy) / det).hypot((-c * dx + a * dy) / det));
    }
    if !geo
        .iter()
        .chain(&residuals)
        .chain(&pixel_residuals)
        .all(|v| v.is_finite())
    {
        return Err("Degenerate affine transform".into());
    }
    Ok(Fit {
        geo,
        native,
        residuals,
        pixel_residuals,
    })
}
fn srs(code: u32) -> Result<SpatialRef> {
    let mut s = SpatialRef::from_epsg(code)?;
    s.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    Ok(s)
}
fn corners(native: &[Point; 4], reference: &SpatialRef) -> Result<[Point; 4]> {
    let mut xs = native.map(|p| p[0]);
    let mut ys = native.map(|p| p[1]);
    CoordTransform::new(reference, &srs(4326)?)?.transform_coords(&mut xs, &mut ys, &mut [])?;
    let result = std::array::from_fn(|i| [xs[i], ys[i]]);
    if !result.iter().all(|p| inside(*p, [180., 85.05112878]))
        || xs.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - xs.iter().copied().fold(f64::INFINITY, f64::min)
            > 180.
    {
        return Err("Footprint crosses unsupported map domain".into());
    }
    Ok(result)
}
fn copy_options() -> RasterCreationOptions {
    RasterCreationOptions::from_iter(["COMPRESS=DEFLATE", "TILED=YES"])
}
fn verify(
    path: &Path,
    reference: &SpatialRef,
    size: (usize, usize),
    bands: usize,
    expected: [f64; 6],
    tolerance: f64,
) -> Result<Dataset> {
    let ds = open_tiff(path, MAX_OUTPUT)?;
    let geo = ds.geo_transform()?;
    if ds.raster_size() != size
        || ds.raster_count() != bands
        || ds.spatial_ref()? != *reference
        || !geo
            .iter()
            .zip(expected)
            .all(|(a, b)| a.is_finite() && (a - b).abs() <= tolerance)
    {
        return Err("Output georeferencing verification failed".into());
    }
    Ok(ds)
}
fn warp_north_up(
    ds: &Dataset,
    output: &Path,
    fitted: &Fit,
    reference: &SpatialRef,
    method: &str,
) -> Result<Value> {
    let first = ds.rasterband(1)?;
    let nodata = first.no_data_value().filter(|v| v.is_finite());
    let kind = unsafe { gdal_sys::GDALGetRasterDataType(first.c_rasterband()) };
    let failure="North-up warp requires equal finite NoData, homogeneous bands and no custom masks or palettes";
    let nodata = nodata.ok_or(failure)?;
    for i in 1..=ds.raster_count() {
        let band = ds.rasterband(i)?;
        let raw = unsafe { band.c_rasterband() };
        if band.no_data_value() != Some(nodata)
            || unsafe {
                gdal_sys::GDALGetRasterDataType(raw) != kind
                    || gdal_sys::GDALGetMaskFlags(raw) != 8
                    || gdal_sys::GDALGetRasterColorInterpretation(raw)
                        == gdal_sys::GDALColorInterp::GCI_AlphaBand
                    || !gdal_sys::GDALGetRasterColorTable(raw).is_null()
            }
        {
            return Err(failure.into());
        }
    }
    let west = fitted
        .native
        .iter()
        .map(|p| p[0])
        .fold(f64::INFINITY, f64::min);
    let east = fitted
        .native
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let south = fitted
        .native
        .iter()
        .map(|p| p[1])
        .fold(f64::INFINITY, f64::min);
    let north = fitted
        .native
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let dx = fitted.geo[1].hypot(fitted.geo[4]);
    let dy = fitted.geo[2].hypot(fitted.geo[5]);
    let w = ((east - west) / dx).ceil();
    let h = ((north - south) / dy).ceil();
    if !w.is_finite() || !h.is_finite() || w < 1. || h < 1. || w * h > 2_000_000. {
        return Err("Warp output exceeds 2 million pixels".into());
    }
    let (w, h) = (w as usize, h as usize);
    let mut mem = ds.create_copy(
        &DriverManager::get_driver_by_name("MEM")?,
        "",
        &Default::default(),
    )?;
    mem.set_geo_transform(&fitted.geo)?;
    mem.set_spatial_ref(reference)?;
    let args = [
        "-of".into(),
        "GTiff".into(),
        "-t_srs".into(),
        reference.to_wkt()?,
        "-te".into(),
        west.to_string(),
        south.to_string(),
        east.to_string(),
        north.to_string(),
        "-ts".into(),
        w.to_string(),
        h.to_string(),
        "-r".into(),
        if method == "nearest" {
            "near".into()
        } else {
            "bilinear".into()
        },
        "-srcnodata".into(),
        nodata.to_string(),
        "-dstnodata".into(),
        nodata.to_string(),
        "-wm".into(),
        "32".into(),
        "-co".into(),
        "COMPRESS=DEFLATE".into(),
        "-co".into(),
        "TILED=YES".into(),
    ];
    let args = args
        .into_iter()
        .map(CString::new)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut argv = args
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    argv.push(ptr::null_mut());
    let dest = CString::new(output.to_str().ok_or("Invalid output path")?)?;
    // The GDAL utility call is synchronous and all input handles/argv are live.
    let warped = unsafe {
        let options = gdal_sys::GDALWarpAppOptionsNew(argv.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err("North-up warp failed".into());
        }
        let mut source = mem.c_dataset();
        let mut usage = 0;
        let raw = gdal_sys::GDALWarp(
            dest.as_ptr(),
            ptr::null_mut(),
            1,
            &mut source,
            options,
            &mut usage,
        );
        gdal_sys::GDALWarpAppOptionsFree(options);
        if raw.is_null() {
            return Err("North-up warp failed".into());
        }
        let ds = Dataset::from_c_dataset(raw);
        if usage != 0 {
            return Err("North-up warp failed".into());
        }
        ds
    };
    warped.close()?;
    let expected = [
        west,
        (east - west) / w as f64,
        0.,
        north,
        0.,
        -(north - south) / h as f64,
    ];
    let checked = verify(output, reference, (w, h), ds.raster_count(), expected, 1e-9)
        .map_err(|_| "Warp output verification failed")?;
    for i in 1..=checked.raster_count() {
        if checked.rasterband(i)?.no_data_value() != Some(nodata) {
            return Err("Warp output verification failed".into());
        }
    }
    Ok(json!({"method":method,"width":w,"height":h,"transform":checked.geo_transform()?}))
}

pub(super) fn solve(source: &Path, config: &Path, output: &Path) -> Result<Value> {
    let info = std::fs::symlink_metadata(config)?;
    if !info.is_file() || info.len() > 65536 {
        return Err("Invalid GCP configuration".into());
    }
    if output.exists() || std::fs::symlink_metadata(output).is_ok() {
        return Err("Output must be a new staged file".into());
    }
    let request: Value = serde_json::from_slice(&std::fs::read(config)?)?;
    let ds = preview::unreferenced(source)?;
    let mut result = preview::inspect_dataset(&ds, source)?;
    if request["mode"] != "solve"
        || request["source_sha256"].as_str() != result["source_sha256"].as_str()
    {
        return Err("Source checksum does not match preview".into());
    }
    let (w, h) = ds.raster_size();
    let epsg = request["epsg"]
        .as_i64()
        .ok_or("Use 3–32 control points and EPSG:4326 or EPSG:3857")?;
    let fitted = fit(&request["points"], w, h, epsg)?;
    let reference = srs(epsg as u32)?;
    let corners = corners(&fitted.native, &reference)?;
    let method = match request.get("warp") {
        None => "none",
        Some(v) => v.as_str().ok_or("Unsupported warp method")?,
    };
    if !matches!(method, "none" | "nearest" | "bilinear") {
        return Err("Unsupported warp method".into());
    }
    if method == "none" {
        let mut copy = ds.create_copy(
            &DriverManager::get_driver_by_name("GTiff")?,
            output,
            &copy_options(),
        )?;
        copy.set_geo_transform(&fitted.geo)?;
        copy.set_spatial_ref(&reference)?;
        copy.close()?;
        verify(
            output,
            &reference,
            (w, h),
            ds.raster_count(),
            fitted.geo,
            1e-12,
        )?;
    } else {
        result["warp"] = warp_north_up(&ds, output, &fitted, &reference, method)?;
    }
    let rms = |v: &[f64]| (dot(v, v) / v.len() as f64).sqrt();
    result["epsg"] = json!(epsg);
    result["transform"] = json!(fitted.geo);
    result["corners"] = json!(corners);
    result["rms"] = json!(rms(&fitted.residuals));
    result["pixel_rms"] = json!(rms(&fitted.pixel_residuals));
    result["redundant"] = json!(fitted.residuals.len() > 3);
    result["residuals"] = json!(fitted.residuals);
    result["pixel_residuals"] = json!(fitted.pixel_residuals);
    Ok(result)
}
