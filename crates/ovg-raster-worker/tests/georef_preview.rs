use base64::{engine::general_purpose::STANDARD, Engine};
use gdal::{raster::Buffer, spatial_ref::SpatialRef, Dataset, DriverManager};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn write_tiff(path: &Path, width: usize, height: usize, values: Vec<f64>) -> Dataset {
    let ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, width, height, 1)
        .unwrap();
    let size = (width, height);
    let mut band = ds.rasterband(1).unwrap();
    band.set_no_data_value(Some(-9999.)).unwrap();
    band.write((0, 0), size, &mut Buffer::new(size, values))
        .unwrap();
    ds
}

fn inspect(path: &Path, success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ovg-raster-worker"))
        .arg("--inspect")
        .arg(path)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.success(), success, "{json}");
    json
}

#[test]
fn inspect_keeps_source_and_mask_and_rejects_a_referenced_tiff() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.tif");
    write_tiff(&path, 3, 2, vec![5., -9999., 5., 5., f64::NAN, 5.])
        .close()
        .unwrap();
    let original = fs::read(&path).unwrap();
    let result = inspect(&path, true);
    assert_eq!(
        result["source_sha256"],
        format!("{:x}", Sha256::digest(&original))
    );
    assert_eq!(
        (result["width"].as_u64(), result["height"].as_u64()),
        (Some(3), Some(2))
    );
    assert_eq!(result["bands"], 1);
    assert_eq!(result["persisted"], false);
    let png = dir.path().join("preview.png");
    fs::write(
        &png,
        STANDARD.decode(result["png"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let image = Dataset::open(png).unwrap();
    assert_eq!(
        image
            .rasterband(1)
            .unwrap()
            .read_band_as::<u8>()
            .unwrap()
            .data(),
        &[128, 0, 128, 128, 0, 128]
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut referenced = write_tiff(&path, 3, 2, vec![1.; 6]);
    referenced
        .set_spatial_ref(&SpatialRef::from_epsg(3857).unwrap())
        .unwrap();
    referenced.close().unwrap();
    assert_eq!(
        inspect(&path, false)["error"],
        "Only unreferenced TIFF input is accepted; existing georeferencing is not overwritten"
    );
}
