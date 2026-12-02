use gdal::{raster::Buffer, spatial_ref::SpatialRef, DriverManager};
use serde_json::{json, Value};
use std::{path::Path, process::Command};

fn write_dem(path: &Path, data: Vec<f64>, crs: u32, geo: [f64; 6]) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut ds = driver
        .create_with_band_type::<f64, _>(path, 4, 4, 1)
        .unwrap();
    ds.set_spatial_ref(&SpatialRef::from_epsg(crs).unwrap())
        .unwrap();
    ds.set_geo_transform(&geo).unwrap();
    let mut band = ds.rasterband(1).unwrap();
    band.set_no_data_value(Some(-9999.)).unwrap();
    band.write((0, 0), (4, 4), &mut Buffer::new((4, 4), data))
        .unwrap();
}
fn run(path: &Path, success: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_ovg-raster-worker"))
        .arg(path)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.success(), success, "{value}");
    value
}

#[test]
fn samples_at_pixel_centres_and_retains_holes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("dem.tif");
    let values = vec![
        -5., 0., 5., 10., 0., 5., 10., 15., 5., 10., 15., 20., 10., 15., 20., -9999.,
    ];
    write_dem(
        &path,
        values,
        3857,
        [11800000., 10., 0., 1200040., 0., -10.],
    );
    let result = run(&path, true);
    assert_eq!(
        result["extent"],
        json!([11800005., 1200005., 11800035., 1200035.])
    );
    assert_eq!(
        result["values"],
        json!([-5., 0., 5., 10., 0., 5., 10., 15., 5., 10., 15., 20., 10., 15., 20., null])
    );
    assert_eq!(result["min_m"], -5.);
    assert_eq!(result["max_m"], 20.);
    assert_eq!(result["valid_count"], 15);
    assert_eq!(result["nodata_count"], 1);
}

#[test]
fn rejects_unrenderable_mesh_and_unsupported_reference() {
    let temp = tempfile::tempdir().unwrap();
    for (name, values, code, error) in [
        (
            "empty",
            vec![-9999.; 16],
            3857,
            "DEM contains no valid elevations",
        ),
        (
            "holes",
            [1., -9999., 1., -9999.].repeat(4),
            3857,
            "No complete DEM mesh cell",
        ),
        (
            "datum",
            vec![1.; 16],
            2154,
            "Only WGS84 geographic, Web Mercator and WGS84 UTM are supported",
        ),
        (
            "range",
            vec![10_001.; 16],
            3857,
            "Declared elevation metres outside supported range",
        ),
    ] {
        let path = temp.path().join(format!("{name}.tif"));
        write_dem(&path, values, code, [1000., 10., 0., 2000., 0., -10.]);
        assert_eq!(run(&path, false)["error"], error);
    }
}
