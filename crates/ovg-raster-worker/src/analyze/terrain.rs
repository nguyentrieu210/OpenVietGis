//! Full-resolution DEM derivatives, viewshed, D8 hydrology and profiles. The algorithms
//! come from the shared ovg-terrain crate or GDAL; this module adapts grids, CRS and limits.
use super::{lonlat, param, reference, round_coords, Input, Result};
use gdal::{
    spatial_ref::{AxisMappingStrategy, CoordTransform},
    Dataset,
};
use ovg_terrain::{drainage, hydrology, terrain_derivatives as td, Grid};
use serde_json::{json, Value};
use std::ptr;

/// D8 routing keeps about 80 bytes per cell inside the worker's 1 GiB address space.
const MAX_ROUTED: usize = 4_000_000;
/// UTM and VN-2000 TM-3 stay within 0.1% in their zones; Web Mercator is at least 0.67% off
/// north-south even at the equator and about 7% at 21°N.
const MAX_SCALE_ERROR: f64 = 0.005;

/// Metres per cell (east-west, north-south) of a projected metre DEM, else `error`.
pub(super) fn metric_cell(input: &Input, error: &str) -> Result<(f64, f64)> {
    let (w, h) = input.ds.raster_size();
    if !input.srs.is_projected() || (input.srs.linear_units() - 1.).abs() > 1e-9 || w.min(h) < 3 {
        return Err(error.into());
    }
    Ok((input.geo[1], input.geo[5].abs()))
}

/// `metric_cell` for tools that report slopes, lengths, areas or volumes: also refuses a CRS
/// whose map metres differ from ground metres at the DEM centre by over 0.5%. Hillshade,
/// aspect and D8 directions only need the cell shape and still accept Web Mercator.
pub(super) fn ground_cell(input: &Input, error: &str) -> Result<(f64, f64)> {
    let cell = metric_cell(input, error)?;
    let (w, h) = input.ds.raster_size();
    let x = input.geo[0] + input.geo[1] * w as f64 / 2.;
    let y = input.geo[3] + input.geo[5] * h as f64 / 2.;
    let distortion = scale_error(input, x, y)?;
    if distortion > MAX_SCALE_ERROR {
        return Err(format!(
            "This CRS distorts ground distances by {:.1}% here (as Web Mercator does); \
             reproject the DEM to VN-2000 or UTM first",
            distortion * 100.
        )
        .into());
    }
    Ok(cell)
}

/// Largest relative difference between 100 map metres east or north of (`x`, `y`) and their
/// length on the CRS ellipsoid.
fn scale_error(input: &Input, x: f64, y: f64) -> Result<f64> {
    let mut geographic = input.srs.geog_cs()?;
    geographic.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    let (mut xs, mut ys) = ([x, x + 100., x], [y, y, y + 100.]);
    CoordTransform::new(&input.srs, &geographic)?.transform_coords(&mut xs, &mut ys, &mut [])?;
    let rad = geographic.angular_units();
    let a = input.srs.semi_major()?;
    let e2 = 1. - (input.srs.semi_minor()? / a).powi(2);
    let lat = ys[0] * rad;
    let s = 1. - e2 * lat.sin().powi(2);
    // Radii of the parallel and of the meridian at the centre.
    let (parallel, meridian) = (a * lat.cos() / s.sqrt(), a * (1. - e2) / s.powf(1.5));
    Ok((1..3)
        .map(|i| {
            let ground = (parallel * (xs[i] - xs[0]) * rad).hypot(meridian * (ys[i] - ys[0]) * rad);
            (ground / 100. - 1.).abs()
        })
        .fold(0., f64::max))
}

fn square(cell: (f64, f64)) -> Result<f64> {
    if (cell.0 - cell.1).abs() > 1e-6 * cell.0 {
        return Err(
            "Hydrology and profiles need square pixels; reproject or resample first".into(),
        );
    }
    Ok(cell.0)
}

/// Sun azimuth and altitude in degrees; defaults 315° and 45°.
pub(super) fn sun(params: &Value) -> Result<(f64, f64)> {
    let azimuth = param(params, "azimuth", 0.0..=360.0, Some(315.))?;
    let altitude = param(params, "altitude", 0.0..=90.0, Some(45.))?;
    Ok((azimuth.rem_euclid(360.), altitude))
}

/// Horn slope (degrees), aspect (degrees from north, downslope), hillshade (0-255) or
/// curvature of `z` (NaN is NoData), `w` cells wide. Edge cells are NaN.
pub(super) fn derivative(
    method: &str,
    z: &[f32],
    w: usize,
    cell: (f64, f64),
    sun: (f64, f64),
) -> Result<Vec<f32>> {
    let g = Grid {
        origin_x: 0.,
        origin_y: 0.,
        gsd: cell.0,
        width: w as u32,
        height: (z.len() / w) as u32,
    };
    let failed = |_| "Terrain calculation failed";
    if method == "curvature" {
        return Ok(td::curvature(g, cell.1, z).map_err(failed)?);
    }
    let policy = td::Policy {
        azimuth_deg: sun.0,
        altitude_deg: sun.1,
        max_cells: z.len(),
        max_work_bytes: u64::MAX,
    };
    let q = td::calculate_rect(g, cell.1, z, policy, || false).map_err(failed)?;
    Ok(match method {
        "slope" => q.slope_deg,
        "aspect" => q.aspect_deg,
        _ => q.hillshade,
    })
}

/// Whole band as f32; NoData and values outside the f32 range are NaN.
pub(super) fn elevations(input: &Input, index: usize) -> Result<Vec<f32>> {
    let (values, valid) = input.band(index)?;
    Ok(values
        .into_iter()
        .zip(valid)
        .map(|(v, ok)| {
            if ok && v.abs() <= f32::MAX as f64 {
                v as f32
            } else {
                f32::NAN
            }
        })
        .collect())
}

/// One WGS84 `[lon, lat]` parameter in raster CRS coordinates.
fn point(input: &Input, value: Option<&Value>) -> Result<Option<[f64; 2]>> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let [x, y] = lonlat(value).ok_or("Points must be WGS84 [longitude, latitude]")?;
    let (mut xs, mut ys) = ([x], [y]);
    CoordTransform::new(&reference(4326)?, &input.srs)?.transform_coords(
        &mut xs,
        &mut ys,
        &mut [],
    )?;
    Ok(Some([xs[0], ys[0]]))
}

/// Row-major cell under raster CRS point `p`.
fn cell_at(input: &Input, p: [f64; 2]) -> Option<usize> {
    let (w, h) = input.ds.raster_size();
    let col = ((p[0] - input.geo[0]) / input.geo[1]).floor();
    let row = ((p[1] - input.geo[3]) / input.geo[5]).floor();
    (col >= 0. && row >= 0. && col < w as f64 && row < h as f64)
        .then(|| row as usize * w + col as usize)
}

fn route(input: &Input, index: usize) -> Result<(Grid, hydrology::ResultGrid)> {
    let cell = metric_cell(
        input,
        "Hydrology requires projected metre DEM (at least 3×3)",
    )?;
    let gsd = square(cell)?;
    let (w, h) = input.ds.raster_size();
    if w * h > MAX_ROUTED {
        return Err("Hydrology limited to 4 million cells; resample first".into());
    }
    let g = Grid {
        origin_x: input.geo[0],
        origin_y: input.geo[3],
        gsd,
        width: w as u32,
        height: h as u32,
    };
    let policy = hydrology::Policy {
        fill_depressions: true,
        max_cells: MAX_ROUTED as u32,
        max_work_bytes: 80 * MAX_ROUTED as u64,
        max_fill_m: 25_000.,
        nodata_drains: true,
    };
    let q = hydrology::route(g, &elevations(input, index)?, policy, || false).map_err(|e| {
        if e == hydrology::Error::Invalid {
            "DEM contains no valid elevations"
        } else {
            "Flow routing failed"
        }
    })?;
    Ok((g, q))
}

/// D8 flow direction (ArcGIS codes 1-128, 0 = outlet), flow accumulation (contributing
/// cells including the cell) or watershed: basins numbered 1..n, or 1 inside / 0 outside
/// the area draining to a pour point snapped to the largest accumulation nearby.
pub(super) fn flow(input: &Input, index: usize, method: &str, params: &Value) -> Result<Vec<f32>> {
    let (g, q) = route(input, index)?;
    let nodata = |i: usize| q.direction[i] == 255;
    let n = q.direction.len();
    Ok(match method {
        "flow_direction" => q
            .direction
            .iter()
            .map(|&d| match d {
                255 => f32::NAN,
                254 => 0.,
                d => (1u32 << d) as f32,
            })
            .collect(),
        "flow_accumulation" => (0..n)
            .map(|i| {
                if nodata(i) {
                    f32::NAN
                } else {
                    q.accumulation[i] as f32
                }
            })
            .collect(),
        _ => {
            if let Some(p) = point(input, params.get("pour_point"))? {
                let start = cell_at(input, p).ok_or("Pour point must be inside the DEM")?;
                let snap = param(params, "snap_cells", 0.0..=50.0, Some(3.))? as i64;
                let (w, h) = (g.width as i64, g.height as i64);
                let (cx, cy) = (
                    (start % g.width as usize) as i64,
                    (start / g.width as usize) as i64,
                );
                let mut pour = start;
                for y in (cy - snap).max(0)..=(cy + snap).min(h - 1) {
                    for x in (cx - snap).max(0)..=(cx + snap).min(w - 1) {
                        let i = (y * w + x) as usize;
                        if !nodata(i) && (nodata(pour) || q.accumulation[i] > q.accumulation[pour])
                        {
                            pour = i;
                        }
                    }
                }
                let inside = hydrology::watershed(g, &q, pour)
                    .map_err(|_| "Pour point must be on valid DEM cells")?;
                (0..n)
                    .map(|i| match (nodata(i), inside[i]) {
                        (true, _) => f32::NAN,
                        (_, true) => 1.,
                        _ => 0.,
                    })
                    .collect()
            } else {
                let mut label = vec![0u32; n];
                let mut next = 0;
                (0..n)
                    .map(|i| {
                        if nodata(i) {
                            return f32::NAN;
                        }
                        let root = q.basin[i] as usize;
                        if label[root] == 0 {
                            next += 1;
                            label[root] = next;
                        }
                        label[root] as f32
                    })
                    .collect()
            }
        }
    })
}

/// GDAL line-of-sight viewshed on the physical DEM band `dem`: 1 visible, 0 not visible,
/// NoData off the DEM or beyond the maximum distance. The grid may be a window of the DEM.
pub(super) fn viewshed(
    input: &Input,
    index: usize,
    dem: &Dataset,
    params: &Value,
) -> Result<([f64; 6], (usize, usize), Vec<f32>)> {
    ground_cell(
        input,
        "Viewshed requires projected metre DEM (at least 3×3)",
    )?;
    let p = point(input, params.get("observer"))?.ok_or("Observer point is required")?;
    cell_at(input, p).ok_or("Observer must be inside the DEM")?;
    let height = param(params, "observer_height", 0.0..=10_000.0, Some(1.6))?;
    let target = param(params, "target_height", 0.0..=10_000.0, Some(0.))?;
    let distance = param(params, "max_distance", 0.0..=1_000_000.0, Some(0.))?;
    let band = dem.rasterband(1)?;
    // SAFETY: the band outlives the synchronous call; GDAL returns an owned MEM dataset.
    let raw = unsafe {
        gdal_sys::GDALViewshedGenerate(
            band.c_rasterband(),
            c"MEM".as_ptr(),
            c"".as_ptr(),
            ptr::null_mut(),
            p[0],
            p[1],
            height,
            target,
            1.,
            0.,
            255.,
            -1.,
            // Earth curvature with standard refraction, as gdal_viewshed.
            0.85714,
            gdal_sys::GDALViewshedMode::GVM_Edge,
            distance,
            None,
            ptr::null_mut(),
            gdal_sys::GDALViewshedOutputType::GVOT_NORMAL,
            ptr::null_mut(),
        )
    };
    if raw.is_null() {
        return Err("Viewshed failed".into());
    }
    let out = unsafe { Dataset::from_c_dataset(raw) };
    let geo = out.geo_transform()?;
    let size = out.raster_size();
    let ox = ((geo[0] - input.geo[0]) / input.geo[1]).round();
    let oy = ((geo[3] - input.geo[3]) / input.geo[5]).round();
    let (w, h) = input.ds.raster_size();
    if ox < 0. || oy < 0. || ox as usize + size.0 > w || oy as usize + size.1 > h {
        return Err("Viewshed grid does not match the DEM".into());
    }
    let (_, valid) = input.band_window(
        index,
        (ox as isize, oy as isize),
        size,
        "Complex bands unsupported",
    )?;
    let seen = out.rasterband(1)?.read_band_as::<f32>()?;
    let mut values: Vec<f32> = seen
        .data()
        .iter()
        .zip(valid)
        .map(|(&v, ok)| if ok && v != 255. { v } else { f32::NAN })
        .collect();
    // No cell lies between the observer and its 8 neighbours, so they are always visible;
    // GDAL 3.8 edge mode reports the diagonal ones hidden.
    let col = ((p[0] - geo[0]) / geo[1]).floor() as i64;
    let row = ((p[1] - geo[3]) / geo[5]).floor() as i64;
    for y in row - 1..=row + 1 {
        for x in col - 1..=col + 1 {
            if (0..size.0 as i64).contains(&x) && (0..size.1 as i64).contains(&y) {
                let v = &mut values[y as usize * size.0 + x as usize];
                if v.is_finite() {
                    *v = 1.;
                }
            }
        }
    }
    Ok((geo, size, values))
}

/// D8 stream reaches whose contributing area reaches `min_area_m2`, as WGS84 GeoJSON.
pub(super) fn streams(input: &Input, index: usize, params: &Value) -> Result<Value> {
    ground_cell(
        input,
        "Hydrology requires projected metre DEM (at least 3×3)",
    )?;
    let (g, q) = route(input, index)?;
    let area = g.gsd * g.gsd;
    let min_area = param(params, "min_area_m2", area..=1e12, Some(1000. * area))?;
    let policy = drainage::Policy {
        min_area_m2: min_area,
        max_cells: MAX_ROUTED,
        max_reaches: 10_000,
        max_vertices: 50_000,
        max_work_bytes: 1 << 30,
    };
    let mut reaches = Vec::new();
    drainage::extract(
        g,
        &q,
        policy,
        || false,
        |r| {
            reaches.push(r);
            Ok(())
        },
    )
    .map_err(|e| {
        if e == drainage::Error::Limit {
            "Stream network too complex; raise the area threshold"
        } else {
            "Stream extraction failed"
        }
    })?;
    let transform = CoordTransform::new(&input.srs, &reference(4326)?)?;
    let mut features = Vec::with_capacity(reaches.len());
    for r in reaches {
        let mut xs: Vec<f64> = r.points.iter().map(|p| p[0]).collect();
        let mut ys: Vec<f64> = r.points.iter().map(|p| p[1]).collect();
        transform.transform_coords(&mut xs, &mut ys, &mut [])?;
        let mut line = json!(xs
            .into_iter()
            .zip(ys)
            .map(|(x, y)| [x, y])
            .collect::<Vec<_>>());
        round_coords(&mut line);
        features.push(json!({"type":"Feature","geometry":{"type":"LineString","coordinates":line},
            "properties":{"contributing_area_m2":r.contributing_area_m2,"length_m":r.length_m,"basin":r.basin}}));
    }
    Ok(json!({"method":"streams","min_area_m2":min_area,
        "geojson":{"type":"FeatureCollection","features":features}}))
}

/// Bilinear DEM samples along a WGS84 polyline every `step` metres, end included.
pub(super) fn profile(input: &Input, index: usize, params: &Value) -> Result<Value> {
    let cell = ground_cell(input, "Profile requires projected metre DEM (at least 3×3)")?;
    let gsd = square(cell)?;
    let line = params
        .get("line")
        .and_then(Value::as_array)
        .filter(|l| (2..=1000).contains(&l.len()))
        .ok_or("Profile line needs 2–1000 WGS84 vertices")?
        .iter()
        .map(|v| -> Result<[f64; 2]> {
            point(input, Some(v))?.ok_or_else(|| "Invalid profile vertex".into())
        })
        .collect::<Result<Vec<_>>>()?;
    let step = param(params, "step_m", 0.001..=100_000.0, Some(gsd))?;
    let (w, h) = input.ds.raster_size();
    let g = Grid {
        origin_x: input.geo[0],
        origin_y: input.geo[3],
        gsd,
        width: w as u32,
        height: h as u32,
    };
    let samples = td::profile(g, &elevations(input, index)?, &line, step, 10_001, || false)
        .map_err(|e| {
            if e == td::Error::Limit {
                "Profile exceeds 10,000 samples; increase the step"
            } else {
                "Invalid profile line"
            }
        })?;
    let mut xs: Vec<f64> = samples.iter().map(|s| s.xy[0]).collect();
    let mut ys: Vec<f64> = samples.iter().map(|s| s.xy[1]).collect();
    CoordTransform::new(&input.srs, &reference(4326)?)?.transform_coords(
        &mut xs,
        &mut ys,
        &mut [],
    )?;
    let heights = samples.iter().filter_map(|s| s.elevation_m);
    let (lo, hi) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| {
        (lo.min(z), hi.max(z))
    });
    let mut points = json!(samples
        .iter()
        .zip(xs.into_iter().zip(ys))
        .map(|(s, (x, y))| json!({"distance_m":s.distance_m,"lon":x,"lat":y,"elevation_m":s.elevation_m}))
        .collect::<Vec<_>>());
    round_coords(&mut points);
    Ok(json!({"method":"profile","step_m":step,
        "length_m":samples.last().map_or(0., |s| s.distance_m),
        "min_m":lo.is_finite().then_some(lo),"max_m":hi.is_finite().then_some(hi),"points":points}))
}
