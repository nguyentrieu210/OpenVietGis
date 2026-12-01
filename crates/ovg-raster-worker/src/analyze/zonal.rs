//! E09 zonal statistics: bounded GDAL polygon masks and blockwise physical-band
//! reads, using the same CRS and statistics contract as the legacy worker.
use super::{reference, Input, Result};
use gdal::{
    raster::rasterize, spatial_ref::CoordTransform, vector::Geometry, Dataset, DriverManager,
};
use serde_json::{json, Value};
use std::path::Path;

const MAX_PIXELS: usize = 20_000_000;

pub(super) struct Window {
    pub(super) offset: (usize, usize),
    pub(super) size: (usize, usize),
    geometry: Geometry,
}

pub(super) fn clip_window(input: &Input, clip: &Value) -> Result<Option<Window>> {
    let kind = clip.get("type").and_then(Value::as_str);
    let coordinates = clip.get("coordinates").unwrap_or(&Value::Null);
    let polygons: Vec<&Value> = match kind {
        Some("Polygon") => vec![coordinates],
        Some("MultiPolygon") => coordinates
            .as_array()
            .ok_or("Invalid polygon")?
            .iter()
            .collect(),
        _ => return Err("Clip must be WGS84 Polygon/MultiPolygon GeoJSON geometry".into()),
    };
    if polygons.is_empty() {
        return Err("Invalid polygon".into());
    }
    let mut count = 0usize;
    let mut west: f64 = 180.;
    let mut east: f64 = -180.;
    for poly in polygons {
        let rings = poly
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or("Invalid polygon")?;
        for ring in rings {
            let ring = ring
                .as_array()
                .filter(|v| v.len() >= 4)
                .ok_or("Polygon rings must be closed")?;
            // JSON may encode an equivalent endpoint as 1 versus 1.0.
            let point = |v: &Value| -> Option<(f64, f64)> {
                let a = v.as_array().filter(|a| a.len() == 2)?;
                Some((a[0].as_f64()?, a[1].as_f64()?))
            };
            if point(&ring[0]) != point(ring.last().unwrap()) {
                return Err("Polygon rings must be closed".into());
            }
            count += ring.len();
            if count > 5000 {
                return Err("Clip maximum 5000 vertices".into());
            }
            for p in ring {
                let (x, y) = point(p)
                    .filter(|(x, y)| {
                        x.is_finite()
                            && y.is_finite()
                            && (-180. ..=180.).contains(x)
                            && (-85.05112878..=85.05112878).contains(y)
                    })
                    .ok_or("Clip coordinates must be WGS84 longitude, latitude")?;
                west = west.min(x);
                east = east.max(x);
                let _ = y;
            }
        }
    }
    if east - west > 180. {
        return Err("Clip must not cross antimeridian".into());
    }
    let geom = Geometry::from_geojson(&clip.to_string()).map_err(|_| "Invalid clip polygon")?;
    if geom.is_empty() || !geom.is_valid() {
        return Err("Invalid clip polygon".into());
    }
    let tr = CoordTransform::new(&reference(4326)?, &input.srs)?;
    let geometry = geom
        .transform(&tr)
        .map_err(|_| "Clip reprojection failed")?;
    if !geometry.is_valid() {
        return Err("Clip reprojection failed".into());
    }
    let e = geometry.envelope();
    if ![e.MinX, e.MaxX, e.MinY, e.MaxY]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err("Invalid projected polygon".into());
    }
    let snap = |v: f64| {
        let rounded = v.round_ties_even();
        if (v - rounded).abs() < 1e-8 {
            rounded
        } else {
            v
        }
    };
    let geo = input.geo;
    let (width, height) = input.ds.raster_size();
    let x0 = snap((e.MinX - geo[0]) / geo[1]).floor().max(0.);
    let x1 = snap((e.MaxX - geo[0]) / geo[1]).ceil().min(width as f64);
    let y0 = snap((e.MaxY - geo[3]) / geo[5]).floor().max(0.);
    let y1 = snap((e.MinY - geo[3]) / geo[5]).ceil().min(height as f64);
    if x1 <= x0 || y1 <= y0 {
        return Ok(None);
    }
    let offset = (x0 as usize, y0 as usize);
    let size = (x1 as usize - offset.0, y1 as usize - offset.1);
    Ok(Some(Window {
        offset,
        size,
        geometry,
    }))
}

// NumPy's contiguous float64 pairwise reduction groups blocks of eight with
// a 128-element recursion cutoff. Preserve this order so variance computed
// from the two legacy moments does not drift on large, nearly constant data.
pub(super) fn pairwise_sum(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 8 {
        return values.iter().fold(-0., |s, x| s + x);
    }
    if n <= 128 {
        let mut a: [f64; 8] = values[..8].try_into().unwrap();
        let end = n - n % 8;
        for chunk in values[8..end].chunks_exact(8) {
            for i in 0..8 {
                a[i] += chunk[i];
            }
        }
        let s = ((a[0] + a[1]) + (a[2] + a[3])) + ((a[4] + a[5]) + (a[6] + a[7]));
        return values[end..].iter().fold(s, |s, x| s + x);
    }
    let middle = (n / 2) & !7;
    pairwise_sum(&values[..middle]) + pairwise_sum(&values[middle..])
}

fn empty(label: &str) -> Value {
    json!({"label":label,"valid":0,"nodata":0,"min":null,"max":null,"mean":null,"std":null,"sum":null})
}

impl Window {
    pub(super) fn mask(&self, input: &Input) -> Result<Dataset> {
        let (ox, oy) = self.offset;
        let (w, h) = self.size;
        let mut mask = DriverManager::get_driver_by_name("MEM")?
            .create_with_band_type::<u8, _>("", w, h, 1)?;
        let mut geo = input.geo;
        geo[0] += ox as f64 * geo[1];
        geo[3] += oy as f64 * geo[5];
        mask.set_geo_transform(&geo)?;
        mask.set_spatial_ref(&input.srs)?;
        rasterize(
            &mut mask,
            &[1],
            std::slice::from_ref(&self.geometry),
            &[1.],
            None,
        )
        .map_err(|_| "Rasterization failed")?;
        Ok(mask)
    }
}

fn zone_stats(input: &Input, index: usize, window: Window, label: &str) -> Result<Value> {
    let (ox, oy) = window.offset;
    let (w, h) = window.size;
    let mask = window.mask(input)?;
    let mask_band = mask.rasterband(1)?;
    let (mut n, mut nd) = (0usize, 0usize);
    let (mut total, mut sq) = (0., 0.);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for y in (0..h).step_by(512) {
        for x in (0..w).step_by(512) {
            let size = ((w - x).min(512), (h - y).min(512));
            let (values, valid) = input.band_window(
                index,
                ((ox + x) as isize, (oy + y) as isize),
                size,
                "Complex bands unsupported",
            )?;
            let inside = mask_band.read_as::<u8>((x as isize, y as isize), size, size, None)?;
            let mut selected = Vec::new();
            for ((value, good), &inside) in values.into_iter().zip(valid).zip(inside.data()) {
                if inside == 0 {
                    continue;
                }
                if !good {
                    nd += 1;
                    continue;
                }
                selected.push(value);
                lo = lo.min(value);
                hi = hi.max(value);
            }
            n += selected.len();
            total += pairwise_sum(&selected);
            for value in &mut selected {
                *value *= *value;
            }
            sq += pairwise_sum(&selected);
        }
    }
    if n == 0 {
        let mut value = empty(label);
        value["nodata"] = json!(nd);
        return Ok(value);
    }
    let mean = total / n as f64;
    let std = (sq / n as f64 - mean * mean).max(0.).sqrt();
    if ![lo, hi, total, mean, std].iter().all(|v| v.is_finite()) {
        return Err("Out of range float values are not JSON compliant".into());
    }
    Ok(
        json!({"label":label,"valid":n,"nodata":nd,"min":lo,"max":hi,"mean":mean,"std":std,"sum":total}),
    )
}

pub(crate) fn zonal(source: &Path, index: usize, config: &Path) -> Result<Value> {
    let input = Input::open_with_limits(source, 64 * 1024 * 1024, MAX_PIXELS, "20,000,000")?;
    let meta = std::fs::symlink_metadata(config)?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err("Invalid report parameters".into());
    }
    let config: Value =
        serde_json::from_slice(&std::fs::read(config)?).map_err(|_| "Invalid report parameters")?;
    let zones = config
        .get("zones")
        .and_then(Value::as_array)
        .filter(|v| (1..=100).contains(&v.len()))
        .ok_or("Provide 1–100 zones")?;
    let mut cumulative = 0usize;
    let mut result = Vec::with_capacity(zones.len());
    for zone in zones {
        let label = zone
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| (1..=160).contains(&s.chars().count()))
            .ok_or("Invalid zone label")?;
        let Some(window) = clip_window(&input, zone.get("geometry").unwrap_or(&Value::Null))?
        else {
            result.push(empty(label));
            continue;
        };
        cumulative += window.size.0 * window.size.1;
        if cumulative > MAX_PIXELS {
            return Err("Zonal report exceeds 20 million cumulative pixels".into());
        }
        result.push(zone_stats(&input, index, window, label)?);
    }
    Ok(json!({"method":"zonal","zones":result}))
}
