use gdal::raster::RasterBand;
use gdal::spatial_ref::{AxisMappingStrategy, SpatialRef};
use gdal::{Dataset, DatasetOptions, GdalOpenFlags};
use serde_json::{json, Value};
use std::{error::Error, ffi::CString, path::Path, ptr};

mod analyze;
mod broker;
mod georeference;
mod preview;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const MEMORY: usize = 1024 * 1024 * 1024;
const WORLD: f64 = 20_037_508.342_789_244;
const MAX_SIDE: usize = 128;

#[cfg(unix)]
fn limits(persistent: bool, store: bool) -> Result<()> {
    // This child only decodes local staged data; mirror the existing unprivileged worker limits.
    if unsafe { libc::geteuid() } == 0 {
        return Err("Unprivileged raster worker required".into());
    }
    for (which, soft, hard) in [
        (libc::RLIMIT_AS, MEMORY, MEMORY),
        (
            libc::RLIMIT_CPU,
            if persistent { 55 } else { 22 },
            if persistent { 60 } else { 24 },
        ),
        (
            libc::RLIMIT_FSIZE,
            if store {
                256 * 1024 * 1024
            } else {
                32 * 1024 * 1024
            },
            if store {
                256 * 1024 * 1024
            } else {
                32 * 1024 * 1024
            },
        ),
    ] {
        let limit = libc::rlimit {
            rlim_cur: soft as _,
            rlim_max: hard as _,
        };
        if unsafe { libc::setrlimit(which, &limit) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn limits(persistent: bool, _store: bool) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    // Keep the job alive throughout GDAL decoding. The handles belong to this child process.
    unsafe {
        let raw = CreateJobObjectW(ptr::null(), ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_PROCESS_TIME;
        info.ProcessMemoryLimit = MEMORY;
        info.BasicLimitInformation.PerProcessUserTimeLimit =
            (if persistent { 60 } else { 24 }) * 10_000_000;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, GetCurrentProcess()) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(job)
    }
}

fn open_tiff(path: &Path, limit: u64) -> Result<Dataset> {
    let info = std::fs::symlink_metadata(path)?;
    if !info.is_file() || info.len() > limit {
        return Err("Invalid staged GeoTIFF".into());
    }
    Ok(Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_RASTER,
            allowed_drivers: Some(&["GTiff"]),
            ..Default::default()
        },
    )?)
}

fn epsg_reference(epsg: u32) -> Result<SpatialRef> {
    let mut srs = SpatialRef::from_epsg(epsg)?;
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    Ok(srs)
}

/// The raster CRS when it is a projected or geographic EPSG CRS (VN-2000 included) whose
/// definition matches its code. Axes are in x, y (longitude, latitude) order.
fn crs(ds: &Dataset) -> Result<(SpatialRef, i32)> {
    let mut srs = ds.spatial_ref().map_err(|_| "CRS is missing")?;
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    let _ = srs.auto_identify_epsg();
    let code = srs.auth_code().unwrap_or(0);
    if code <= 0
        || srs.auth_name().as_deref() != Some("EPSG")
        || !(srs.is_projected() || srs.is_geographic())
    {
        return Err("CRS must be a projected or geographic EPSG coordinate system".into());
    }
    if srs != epsg_reference(code as u32)? {
        return Err("CRS definition does not match its EPSG code".into());
    }
    Ok((srs, code))
}

fn band_is_complex(band: &RasterBand<'_>) -> bool {
    // The safe wrapper maps complex data types to Unknown. Query the original GDAL type.
    // SAFETY: the band handle is valid for the duration of the call.
    unsafe {
        gdal_sys::GDALDataTypeIsComplex(gdal_sys::GDALGetRasterDataType(band.c_rasterband())) != 0
    }
}

fn source(path: &Path) -> Result<(Dataset, i32)> {
    let ds = open_tiff(path, 64 * 1024 * 1024)?;
    let (w, h) = ds.raster_size();
    if w.saturating_mul(h) > 20_000_000 || !(1..=16).contains(&ds.raster_count()) {
        return Err("GeoTIFF must have 1–16 bands and at most 20,000,000 pixels".into());
    }
    let affine = ds.geo_transform().ok().filter(|a| {
        a.iter().all(|v| v.is_finite()) && a[1] > 0. && a[5] < 0. && a[2] == 0. && a[4] == 0.
    });
    if affine.is_none() {
        return Err("North-up GeoTIFF with valid affine georeferencing required".into());
    }
    let (_, code) = crs(&ds)?;
    let band = ds.rasterband(1)?;
    let complex = band_is_complex(&band);
    if ds.raster_count() != 1 || complex {
        return Err("DEM must have one real-valued elevation band".into());
    }
    if w.min(h) < 2 {
        return Err("DEM needs at least 2 by 2 pixels".into());
    }
    Ok((ds, code))
}

fn grid(source: &Dataset) -> Result<([f64; 4], usize, usize)> {
    // GDAL owns the virtual dataset. Its source outlives this local VRT.
    let raw = unsafe {
        gdal_sys::GDALAutoCreateWarpedVRT(
            source.c_dataset(),
            ptr::null(),
            c"EPSG:3857".as_ptr(),
            gdal_sys::GDALResampleAlg::GRA_NearestNeighbour,
            0.,
            ptr::null(),
        )
    };
    if raw.is_null() {
        return Err("Cannot project DEM".into());
    }
    let vrt = unsafe { Dataset::from_c_dataset(raw) };
    let geo = vrt.geo_transform()?;
    let (w, h) = vrt.raster_size();
    let left = geo[0];
    let top = geo[3];
    let right = left + w as f64 * geo[1];
    let bottom = top + h as f64 * geo[5];
    let bounds = [left, bottom, right, top];
    if !bounds.iter().all(|v| v.is_finite() && v.abs() <= WORLD) {
        return Err("DEM outside Web Mercator domain".into());
    }
    let dx = right - left;
    let dy = top - bottom;
    if dx <= 0. || dy <= 0. || dx > 100_000. || dy > 100_000. {
        return Err("Local terrain coverage limited to 100 km Web Mercator grid per side".into());
    }
    let side = |size: usize, span: f64| {
        2.max(
            size.min(MAX_SIDE)
                .min((MAX_SIDE as f64 * span / dx.max(dy)).ceil() as usize),
        )
    };
    Ok((bounds, side(w, dx), side(h, dy)))
}

fn sample_grid(source: &Dataset, bounds: [f64; 4], cols: usize, rows: usize) -> Result<Dataset> {
    let mut args = vec![
        "-of".into(),
        "MEM".into(),
        "-t_srs".into(),
        "EPSG:3857".into(),
        "-te".into(),
    ];
    args.extend(bounds.map(|v| v.to_string()));
    args.extend([
        "-ts".into(),
        cols.to_string(),
        rows.to_string(),
        "-r".into(),
        "near".into(),
        "-dstnodata".into(),
        "nan".into(),
        "-ot".into(),
        "Float64".into(),
    ]);
    let args = args
        .into_iter()
        .map(CString::new)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut argv = args
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    argv.push(ptr::null_mut());
    // Arguments and the source remain live for the synchronous GDAL utility call.
    unsafe {
        let options = gdal_sys::GDALWarpAppOptionsNew(argv.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err("Cannot sample DEM".into());
        }
        let mut input = source.c_dataset();
        let mut usage_error = 0;
        let raw = gdal_sys::GDALWarp(
            c"".as_ptr(),
            ptr::null_mut(),
            1,
            &mut input,
            options,
            &mut usage_error,
        );
        gdal_sys::GDALWarpAppOptionsFree(options);
        if raw.is_null() {
            return Err("Cannot sample DEM".into());
        }
        let ds = Dataset::from_c_dataset(raw);
        if usage_error != 0 || ds.raster_size() != (cols, rows) {
            return Err("Cannot sample DEM".into());
        }
        Ok(ds)
    }
}

fn terrain(path: &Path) -> Result<Value> {
    let (source, code) = source(path)?;
    let (bounds, cols, rows) = grid(&source)?;
    let sampled = sample_grid(&source, bounds, cols, rows)?;
    let band = sampled.rasterband(1)?;
    let heights = band.read_band_as::<f64>()?;
    let mask = band.open_mask_band()?.read_band_as::<u8>()?;
    let mut values = Vec::with_capacity(cols * rows);
    let mut valid = 0;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for (&v, &m) in heights.data().iter().zip(mask.data()) {
        if m == 0 || !v.is_finite() {
            values.push(None);
            continue;
        }
        if !(-12_000.0..=10_000.0).contains(&v) {
            return Err("Declared elevation metres outside supported range".into());
        }
        values.push(Some(v));
        min = min.min(v);
        max = max.max(v);
        valid += 1;
    }
    if valid == 0 {
        return Err("DEM contains no valid elevations".into());
    }
    let cell = (0..rows - 1).any(|y| {
        (0..cols - 1).any(|x| {
            let i = y * cols + x;
            [i, i + 1, i + cols, i + cols + 1]
                .iter()
                .all(|k| values[*k].is_some())
        })
    });
    if !cell {
        return Err("No complete DEM mesh cell".into());
    }
    let [left, bottom, right, top] = bounds;
    let hx = (right - left) / cols as f64 / 2.;
    let hy = (top - bottom) / rows as f64 / 2.;
    Ok(
        json!({"crs_code":3857,"source_crs_code":code,"width":cols,"height":rows,"extent":[left+hx,bottom+hy,right-hx,top-hy],
        "values":values,"min_m":min,"max_m":max,"valid_count":valid,"nodata_count":values.len()-valid,
        "resampling":"nearest-cell-centre","sampled":true,"survey_grade":false}),
    )
}

fn run() -> Result<Value> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or("Expected a staged GeoTIFF")?;
    let report = matches!(
        first.to_str(),
        Some("--zonal" | "--profile" | "--streams" | "--polygonize")
    );
    let store = first == "--store" || first == "--store-brokered";
    let _limits = limits(report || first == "--contour" || store, store)?;
    for (key, value) in [
        ("PROJ_NETWORK", "OFF"),
        ("GDAL_NUM_THREADS", "1"),
        ("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR"),
        ("GDAL_PAM_ENABLED", "NO"),
        ("GDAL_TIFF_INTERNAL_MASK", "YES"),
    ] {
        gdal::config::set_config_option(key, value)?;
    }
    unsafe {
        gdal_sys::GDALSetCacheMax64(32 * 1024 * 1024);
        gdal_sys::OSRSetPROJEnableNetwork(0);
    }
    if store {
        let rest: Vec<_> = args.collect();
        if rest.len() != 7 {
            return Err(
                "Expected source, second, method, bands, output directory and config".into(),
            );
        }
        let second = (rest[1] != "-").then(|| Path::new(&rest[1]));
        let method = rest[2].to_str().ok_or("Unsupported operation")?;
        let band = |v: &std::ffi::OsStr| -> Result<usize> {
            v.to_str()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=16).contains(n))
                .ok_or_else(|| "Band index outside raster".into())
        };
        let source = if first == "--store" {
            Path::new(&rest[0])
        } else {
            // A brokered cloud object is published only as a band or RGB layer (SPEC 103).
            let size = rest[0]
                .to_str()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or("Invalid brokered raster size")?;
            if second.is_some() || !matches!(method, "band" | "rgb") {
                return Err("Unsupported operation".into());
            }
            Path::new(broker::install(size)?)
        };
        let mut value = analyze::store(
            source,
            second,
            method,
            band(&rest[3])?,
            band(&rest[4])?,
            Path::new(&rest[5]),
            Path::new(&rest[6]),
        )?;
        if let Some(level) = broker::LEVEL.get() {
            value["source_raster"] = level.clone();
        }
        return Ok(value);
    }
    if first == "--analyze" {
        let rest: Vec<_> = args.collect();
        if rest.len() != 6 {
            return Err("Expected source, second, method, bands and output".into());
        }
        let second = (rest[1] != "-").then(|| Path::new(&rest[1]));
        let method = rest[2].to_str().ok_or("Unsupported operation")?;
        let band = |value: &std::ffi::OsStr| -> Result<usize> {
            let n = value
                .to_str()
                .ok_or("Band index outside raster")?
                .parse::<usize>()?;
            if !(1..=16).contains(&n) {
                return Err("Band index outside raster".into());
            }
            Ok(n)
        };
        return analyze::analyze(
            Path::new(&rest[0]),
            second,
            method,
            band(&rest[3])?,
            band(&rest[4])?,
            Path::new(&rest[5]),
        );
    }
    match (args.next(), args.next(), args.next(), args.next()) {
        (None, None, None, None) => terrain(Path::new(&first)),
        (Some(path), None, None, None) if first == "--inspect" => {
            preview::inspect(Path::new(&path))
        }
        (Some(source), Some(config), Some(output), None) if first == "--solve" => {
            georeference::solve(Path::new(&source), Path::new(&config), Path::new(&output))
        }
        (Some(source), Some(band), Some(interval), None) if first == "--contour" => {
            let band = band
                .to_str()
                .ok_or("Band index outside raster")?
                .parse::<usize>()
                .map_err(|_| "Band index outside raster")?;
            let interval = interval
                .to_str()
                .ok_or("Contour interval must be positive")?
                .parse::<f64>()
                .map_err(|_| "Contour interval must be positive")?;
            analyze::contour(Path::new(&source), band, interval)
        }
        (Some(source), Some(band), Some(config), None) if report => {
            let band = band
                .to_str()
                .ok_or("Band index outside raster")?
                .parse::<usize>()
                .map_err(|_| "Band index outside raster")?;
            match first.to_str() {
                Some("--zonal") => analyze::zonal(Path::new(&source), band, Path::new(&config)),
                Some(flag) => analyze::report(flag, Path::new(&source), band, Path::new(&config)),
                None => Err("Unsupported operation".into()),
            }
        }
        _ => Err("Expected a staged GeoTIFF or bounded GCP solve".into()),
    }
}

fn main() {
    // Brokered output follows the range requests as one final `J` frame.
    let frame = if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--store-brokered")
    {
        "J"
    } else {
        ""
    };
    match run() {
        Ok(value) => println!("{frame}{value}"),
        Err(error) => {
            println!(
                "{frame}{}",
                json!({"error":error.to_string().chars().take(250).collect::<String>()})
            );
            std::process::exit(1);
        }
    }
}
