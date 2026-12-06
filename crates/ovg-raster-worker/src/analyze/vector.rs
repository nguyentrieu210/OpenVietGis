//! Raster-vector conversion through GDAL: polygonize a band, rasterize WGS84 features and
//! grid WGS84 points (IDW or TIN) into a projected DEM. Inputs are bounded before GDAL runs.
use super::{
    grid_input, lonlat, param, persistent::physical, positions, reference, round_coords, Input,
    Result, NODATA,
};
use gdal::{
    raster::{rasterize as burn, RasterizeOptions},
    spatial_ref::{CoordTransform, SpatialRef},
    vector::{Geometry, LayerAccess, LayerOptions, OGRFieldType, OGRwkbGeometryType},
    Dataset, DriverManager,
};
use serde_json::{json, Value};
use std::{ffi::CString, ptr};

const MAX_VERTICES: usize = 50_000;

/// Target projected metre CRS from `params.epsg`.
fn projected(params: &Value) -> Result<(SpatialRef, i32)> {
    let code = params
        .get("epsg")
        .and_then(Value::as_u64)
        .and_then(|c| u32::try_from(c).ok())
        .ok_or("Choose a projected EPSG code")?;
    let srs = reference(code).map_err(|_| "Unknown EPSG code")?;
    if !srs.is_projected() || (srs.linear_units() - 1.).abs() > 1e-9 {
        return Err("Choose a projected EPSG CRS in metres".into());
    }
    Ok((srs, code as i32))
}

/// North-up grid of `pixel` cells whose centres start on the envelope minimum.
fn cover(env: [f64; 4], pixel: f64, limit: usize) -> Result<([f64; 6], (usize, usize))> {
    let w = ((env[2] - env[0]) / pixel).floor() + 1.;
    let h = ((env[3] - env[1]) / pixel).floor() + 1.;
    if !(w * h <= limit as f64) || !env.iter().all(|v| v.is_finite()) {
        return Err(format!("Output exceeds {limit} pixels; increase the pixel size").into());
    }
    let left = env[0] - pixel / 2.;
    let top = env[1] - pixel / 2. + h * pixel;
    Ok(([left, pixel, 0., top, 0., -pixel], (w as usize, h as usize)))
}

fn extend(env: &mut [f64; 4], x: f64, y: f64) {
    *env = [env[0].min(x), env[1].min(y), env[2].max(x), env[3].max(y)];
}

/// WGS84 polygons of equal-valued cells, `value` attribute, 8-connected off.
pub(super) fn polygonize(input: &Input, index: usize) -> Result<Value> {
    let (w, h) = input.ds.raster_size();
    if w * h > 4_000_000 {
        return Err("Polygonize limited to 4 million pixels; resample first".into());
    }
    let raster = physical(input, index)?;
    let band = raster.rasterband(1)?;
    let mask = band.open_mask_band()?;
    let mut vector = DriverManager::get_driver_by_name("Memory")?.create_vector_only("")?;
    let mut layer = vector.create_layer(LayerOptions {
        name: "polygons",
        srs: Some(&input.srs),
        ty: OGRwkbGeometryType::wkbPolygon,
        options: None,
    })?;
    layer.create_defn_fields(&[("value", OGRFieldType::OFTReal)])?;
    // SAFETY: band, mask and layer stay alive across the synchronous call.
    let status = unsafe {
        gdal_sys::GDALFPolygonize(
            band.c_rasterband(),
            mask.c_rasterband(),
            layer.c_layer(),
            0,
            ptr::null_mut(),
            None,
            ptr::null_mut(),
        )
    };
    if status != gdal_sys::CPLErr::CE_None {
        return Err("Polygonize failed".into());
    }
    let transform = CoordTransform::new(&input.srs, &reference(4326)?)?;
    let (mut features, mut vertices) = (Vec::new(), 0);
    for feature in layer.features() {
        let Some(geometry) = feature.geometry().filter(|g| !g.is_empty()) else {
            continue;
        };
        let value = feature.field_as_double(0)?.filter(|v| v.is_finite());
        let geometry = geometry
            .transform(&transform)
            .map_err(|_| "Polygon reprojection failed")?;
        let mut geometry: Value = serde_json::from_str(&geometry.json()?)?;
        vertices += positions(&geometry["coordinates"]);
        if vertices > MAX_VERTICES || features.len() >= 10_000 {
            return Err("Polygon result too complex; reclassify or resample first".into());
        }
        round_coords(&mut geometry);
        features.push(json!({"type":"Feature","geometry":geometry,"properties":{"value":value}}));
    }
    Ok(json!({"method":"polygonize","geojson":{"type":"FeatureCollection","features":features}}))
}

/// Burn WGS84 GeoJSON features into a new projected grid: the numeric `field` value, or 1.
/// Features without a numeric value are skipped.
pub(super) fn rasterize(params: &Value) -> Result<Input> {
    let (srs, epsg) = projected(params)?;
    let pixel = param(params, "pixel_size", 0.01..=100_000.0, None)?;
    let field = params.get("field").and_then(Value::as_str);
    let features = params
        .get("features")
        .and_then(Value::as_array)
        .filter(|f| (1..=10_000).contains(&f.len()))
        .ok_or("Provide 1–10,000 GeoJSON features")?;
    let transform = CoordTransform::new(&reference(4326)?, &srs)?;
    let (mut geometries, mut values, mut vertices) = (Vec::new(), Vec::new(), 0);
    let mut env = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for feature in features {
        let value = match field {
            None => 1.,
            Some(key) => match feature["properties"][key].as_f64() {
                Some(v) if v.abs() <= f32::MAX as f64 && v as f32 != NODATA => v,
                _ => continue,
            },
        };
        let geometry = &feature["geometry"];
        if geometry.is_null() {
            continue;
        }
        vertices += positions(&geometry["coordinates"]);
        if vertices > 500_000 {
            return Err("Rasterize maximum 500,000 vertices".into());
        }
        let g = Geometry::from_geojson(&geometry.to_string()).map_err(|_| "Invalid geometry")?;
        let e = g.envelope();
        if e.MinX < -180. || e.MaxX > 180. || e.MinY < -90. || e.MaxY > 90. {
            return Err("Features must be WGS84 longitude, latitude".into());
        }
        let g = g
            .transform(&transform)
            .map_err(|_| "Feature reprojection failed")?;
        let e = g.envelope();
        extend(&mut env, e.MinX, e.MinY);
        extend(&mut env, e.MaxX, e.MaxY);
        geometries.push(g);
        values.push(value);
    }
    if geometries.is_empty() {
        return Err("No feature has a geometry and a numeric value".into());
    }
    let (geo, size) = cover(env, pixel, 20_000_000)?;
    let mut input = grid_input(srs, epsg, geo, size, vec![f32::NAN; size.0 * size.1])?;
    let options = RasterizeOptions {
        all_touched: params["all_touched"].as_bool().unwrap_or(false),
        ..Default::default()
    };
    burn(&mut input.ds, &[1], &geometries, &values, Some(options))
        .map_err(|_| "Rasterize failed")?;
    Ok(input)
}

/// DEM from WGS84 `[lon, lat, z]` points: IDW over the 12 nearest points within `radius`
/// (cells without points stay NoData) or linear interpolation in a Delaunay TIN (NoData
/// outside the hull).
pub(super) fn interpolate(params: &Value) -> Result<Input> {
    let (srs, epsg) = projected(params)?;
    let pixel = param(params, "pixel_size", 0.01..=100_000.0, None)?;
    let tin = match params.get("algorithm").and_then(Value::as_str) {
        Some("tin") => true,
        Some("idw") => false,
        _ => return Err("Interpolation must be idw or tin".into()),
    };
    let points = params
        .get("points")
        .and_then(Value::as_array)
        .filter(|p| (3..=50_000).contains(&p.len()))
        .ok_or("Provide 3–50,000 points [longitude, latitude, z]")?;
    let (mut xs, mut ys, mut zs) = (Vec::new(), Vec::new(), Vec::new());
    for p in points {
        let a = p.as_array().filter(|a| a.len() == 3);
        let lonlat = a.and_then(|a| lonlat(&json!([a[0], a[1]])));
        let z = a
            .and_then(|a| a[2].as_f64())
            .filter(|z| z.abs() <= 100_000.);
        let (Some([x, y]), Some(z)) = (lonlat, z) else {
            return Err("Points must be [longitude, latitude, z]".into());
        };
        xs.push(x);
        ys.push(y);
        zs.push(z);
    }
    CoordTransform::new(&reference(4326)?, &srs)?.transform_coords(&mut xs, &mut ys, &mut [])?;
    let mut env = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (&x, &y) in xs.iter().zip(&ys) {
        extend(&mut env, x, y);
    }
    let (geo, (w, h)) = cover(env, pixel, 2_000_000)?;
    let mut vector = DriverManager::get_driver_by_name("Memory")?.create_vector_only("")?;
    {
        let mut layer = vector.create_layer(LayerOptions {
            name: "points",
            srs: Some(&srs),
            ty: OGRwkbGeometryType::wkbPoint25D,
            options: None,
        })?;
        for i in 0..zs.len() {
            let mut g = Geometry::empty(OGRwkbGeometryType::wkbPoint25D)?;
            g.add_point((xs[i], ys[i], zs[i]));
            layer.create_feature(g)?;
        }
    }
    let algorithm = if tin {
        "linear:radius=0:nodata=-9999".to_owned()
    } else {
        // Default search radius: about 3 mean point spacings, so each cell sees ~30 points.
        let area = ((env[2] - env[0]) * (env[3] - env[1])).max(pixel * pixel);
        let spacing = (area / zs.len() as f64).sqrt();
        let radius = param(
            params,
            "radius",
            pixel..=10_000_000.0,
            Some((3. * spacing).max(2. * pixel)),
        )?;
        let power = param(params, "power", 1.0..=6.0, Some(2.))?;
        format!("invdistnn:power={power}:smoothing=0:radius={radius}:max_points=12:min_points=1:nodata=-9999")
    };
    let (left, top) = (geo[0], geo[3]);
    let (right, bottom) = (left + w as f64 * pixel, top - h as f64 * pixel);
    let args = [
        "-of".to_owned(),
        "MEM".to_owned(),
        "-ot".to_owned(),
        "Float32".to_owned(),
        "-txe".to_owned(),
        left.to_string(),
        right.to_string(),
        "-tye".to_owned(),
        bottom.to_string(),
        top.to_string(),
        "-outsize".to_owned(),
        w.to_string(),
        h.to_string(),
        "-a".to_owned(),
        algorithm,
    ]
    .into_iter()
    .map(CString::new)
    .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut argv = args
        .iter()
        .map(|a| a.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    argv.push(ptr::null_mut());
    // SAFETY: argv and the source dataset stay alive across the synchronous utility call.
    let out = unsafe {
        let options = gdal_sys::GDALGridOptionsNew(argv.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err("Interpolation failed".into());
        }
        let mut usage = 0;
        let raw = gdal_sys::GDALGrid(c"".as_ptr(), vector.c_dataset(), options, &mut usage);
        gdal_sys::GDALGridOptionsFree(options);
        if raw.is_null() || usage != 0 {
            return Err("Interpolation failed".into());
        }
        Dataset::from_c_dataset(raw)
    };
    if out.raster_size() != (w, h) {
        return Err("Interpolation failed".into());
    }
    let south_up = out.geo_transform()?[5] > 0.;
    let data = out
        .rasterband(1)?
        .read_band_as::<f32>()?
        .into_shape_and_vec()
        .1;
    let mut values = Vec::with_capacity(w * h);
    for row in 0..h {
        let row = if south_up { h - 1 - row } else { row };
        values.extend(data[row * w..(row + 1) * w].iter().map(|&v| {
            if v == NODATA {
                f32::NAN
            } else {
                v
            }
        }));
    }
    grid_input(srs, epsg, geo, (w, h), values)
}
