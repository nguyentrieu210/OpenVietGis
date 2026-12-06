use gdal::{raster::Buffer, spatial_ref::SpatialRef, DriverManager};
use serde_json::{json, Value};
use std::{path::Path, process::Command};

fn write_dem(path: &Path, data: Vec<f64>, srs: &SpatialRef, geo: [f64; 6]) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut ds = driver
        .create_with_band_type::<f64, _>(path, 4, 4, 1)
        .unwrap();
    ds.set_spatial_ref(srs).unwrap();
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
        &SpatialRef::from_epsg(3857).unwrap(),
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
    for (name, values, srs, error) in [
        (
            "empty",
            vec![-9999.; 16],
            "EPSG:3857",
            "DEM contains no valid elevations",
        ),
        (
            "holes",
            [1., -9999., 1., -9999.].repeat(4),
            "EPSG:3857",
            "No complete DEM mesh cell",
        ),
        (
            "datum",
            vec![1.; 16],
            "+proj=tmerc +lat_0=0 +lon_0=105.5 +k=0.9999 +x_0=500000 +y_0=0 +ellps=WGS84 +units=m +no_defs",
            "CRS must be a projected or geographic EPSG coordinate system",
        ),
        (
            "range",
            vec![10_001.; 16],
            "EPSG:3857",
            "Declared elevation metres outside supported range",
        ),
    ] {
        let path = temp.path().join(format!("{name}.tif"));
        let srs = SpatialRef::from_definition(srs).unwrap();
        write_dem(&path, values, &srs, [1000., 10., 0., 2000., 0., -10.]);
        assert_eq!(run(&path, false)["error"], error);
    }
}

#[test]
fn accepts_vn2000_projected_dem() {
    let temp = tempfile::tempdir().unwrap();
    for code in [3405, 9210] {
        let path = temp.path().join(format!("vn{code}.tif"));
        let srs = SpatialRef::from_epsg(code).unwrap();
        write_dem(
            &path,
            vec![5.; 16],
            &srs,
            [500000., 10., 0., 1200040., 0., -10.],
        );
        let result = run(&path, true);
        assert_eq!(result["crs_code"], 3857);
        assert_eq!(result["source_crs_code"], code);
        assert_eq!(result["min_m"], 5.);
    }
}
