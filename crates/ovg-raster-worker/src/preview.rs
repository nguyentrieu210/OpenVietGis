use super::{open_tiff, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use gdal::{raster::Buffer, Dataset, DriverManager, Metadata};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs::File, io, path::Path};

pub(super) fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let index = (sorted.len() - 1) as f64 * fraction;
    let lower = sorted[index.floor() as usize];
    let upper = sorted[index.ceil() as usize];
    let weight = index.fract();
    // Match NumPy's linear interpolation from the nearer endpoint.
    if weight < 0.5 {
        lower + (upper - lower) * weight
    } else {
        upper - (upper - lower) * (1.0 - weight)
    }
}

fn grayscale(values: &[f64], mask: &[u8]) -> Vec<u8> {
    let mut valid: Vec<_> = values
        .iter()
        .zip(mask)
        .filter_map(|(&v, &m)| (m != 0 && v.is_finite()).then_some(v))
        .collect();
    let mut pixels = vec![0; values.len()];
    if valid.is_empty() {
        return pixels;
    }
    valid.sort_unstable_by(f64::total_cmp);
    let low = percentile(&valid, 0.02);
    let high = percentile(&valid, 0.98);
    for ((pixel, &value), &m) in pixels.iter_mut().zip(values).zip(mask) {
        if m != 0 && value.is_finite() {
            *pixel = if high > low {
                ((value - low) / (high - low).max(1e-12) * 255.).clamp(0., 255.) as u8
            } else {
                128
            };
        }
    }
    pixels
}

pub(super) fn unreferenced(path: &Path) -> Result<Dataset> {
    let ds = open_tiff(path, 32 * 1024 * 1024)?;
    let (w, h) = ds.raster_size();
    let bands = ds.raster_count();
    if w.min(h) < 2 || w.saturating_mul(h) > 2_000_000 || !(1..=16).contains(&bands) {
        return Err("Raster limit: 2 million pixels, 1–16 bands".into());
    }
    if ds.spatial_ref().is_ok()
        || ds.geo_transform().is_ok()
        || !ds.gcps().is_empty()
        || ["RPC", "GEOLOCATION"]
            .iter()
            .any(|d| ds.metadata_domain(d).is_some_and(|m| !m.is_empty()))
    {
        return Err(
            "Only unreferenced TIFF input is accepted; existing georeferencing is not overwritten"
                .into(),
        );
    }
    for index in 1..=bands {
        let band = ds.rasterband(index)?;
        // gdal's safe type enum maps complex samples to Unknown.
        if unsafe {
            gdal_sys::GDALDataTypeIsComplex(gdal_sys::GDALGetRasterDataType(band.c_rasterband()))
        } != 0
        {
            return Err("Complex-valued raster is unsupported".into());
        }
    }
    Ok(ds)
}

pub(super) fn inspect(path: &Path) -> Result<Value> {
    let ds = unreferenced(path)?;
    inspect_dataset(&ds, path)
}

pub(super) fn inspect_dataset(ds: &Dataset, path: &Path) -> Result<Value> {
    let (w, h) = ds.raster_size();
    let bands = ds.raster_count();
    let ratio = (512. / w.max(h) as f64).min(1.);
    let side = |n| ((n as f64 * ratio).round_ties_even() as usize).max(1);
    let size = (side(w), side(h));
    let band = ds.rasterband(1)?;
    let data = band.read_as::<f64>((0, 0), (w, h), size, None)?;
    let mask = band
        .open_mask_band()?
        .read_as::<u8>((0, 0), (w, h), size, None)?;
    let mut pixels = Buffer::new(size, grayscale(data.data(), mask.data()));
    let image = DriverManager::get_driver_by_name("MEM")?
        .create_with_band_type::<u8, _>("", size.0, size.1, 1)?;
    image.rasterband(1)?.write((0, 0), size, &mut pixels)?;
    let png_path = "/vsimem/georef-preview.png";
    image
        .create_copy(
            &DriverManager::get_driver_by_name("PNG")?,
            png_path,
            &Default::default(),
        )?
        .close()?;
    let png = gdal::vsi::get_vsi_mem_file_bytes_owned(png_path)?;
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(
        json!({"width":w,"height":h,"bands":bands,"source_sha256":format!("{:x}",hash.finalize()),
        "png":STANDARD.encode(png),"persisted":false}),
    )
}
