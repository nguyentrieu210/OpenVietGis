use gdal::{
    raster::Buffer,
    spatial_ref::{AxisMappingStrategy, SpatialRef},
    DriverManager,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
const ND: f64 = -9999.;

fn fixture(
    path: &Path,
    epsg: u32,
    values: Vec<f64>,
    size: (usize, usize),
    scale: f64,
    offset: f64,
) {
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, size.0, size.1, 1)
        .unwrap();
    let geo = if epsg == 4326 {
        [106.6, 0.0001, 0., 10.8, 0., -0.0001]
    } else {
        [11800000., 10., 0., 1200010., 0., -10.]
    };
    ds.set_geo_transform(&geo).unwrap();
    let mut srs = SpatialRef::from_epsg(epsg).unwrap();
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    ds.set_spatial_ref(&srs).unwrap();
    let mut band = ds.rasterband(1).unwrap();
    band.set_no_data_value(Some(ND)).unwrap();
    band.set_scale(scale).unwrap();
    band.set_offset(offset).unwrap();
    band.write((0, 0), size, &mut Buffer::new(size, values))
        .unwrap();
    ds.close().unwrap();
}

fn invoke(source: &Path, band: &str, interval: &str, ok: bool) -> Value {
    let reply = Command::new(WORKER)
        .arg("--contour")
        .arg(source)
        .arg(band)
        .arg(interval)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert_eq!(reply.status.success(), ok, "{value}");
    value
}

#[test]
fn contour_preserves_source_and_returns_wgs84_lines_at_physical_elevations() {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("dem.tif");
    fixture(
        &source,
        3857,
        vec![0., 5., 10., 15., 0., 5., 10., 15., 0., 5., 10., 15.],
        (4, 3),
        2.,
        10.,
    );
    let original = fs::read(&source).unwrap();
    let v = invoke(&source, "1", "10", true);
    let features = v["geojson"]["features"].as_array().unwrap();
    assert!(!features.is_empty());
    assert_eq!(v["method"], "contour");
    assert_eq!(v["geojson"]["type"], "FeatureCollection");
    for f in features {
        assert_eq!(f["geometry"]["type"], "LineString");
        let elevation = f["properties"]["elevation"].as_f64().unwrap();
        assert_eq!(elevation % 10., 0.);
        assert!((10. ..=40.).contains(&elevation));
        for pt in f["geometry"]["coordinates"].as_array().unwrap() {
            assert!((105. ..108.).contains(&pt[0].as_f64().unwrap()));
            assert!((10. ..12.).contains(&pt[1].as_f64().unwrap()));
        }
    }
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn contour_rejects_invalid_input_and_resource_limits() {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("dem.tif");
    fixture(&source, 4326, vec![0., 10., 20., 30.], (2, 2), 1., 0.);
    for interval in ["0", "-1", "NaN", "inf"] {
        assert_eq!(
            invoke(&source, "1", interval, false)["error"],
            "Contour interval must be positive"
        );
    }
    assert_eq!(
        invoke(&source, "2", "10", false)["error"],
        "Band index outside raster"
    );
    assert_eq!(
        invoke(&source, "1", "0.01", false)["error"],
        "Maximum 100 contour levels; increase interval"
    );
    let empty = d.path().join("empty.tif");
    fixture(&empty, 4326, vec![ND; 4], (2, 2), 1., 0.);
    assert_eq!(invoke(&empty, "1", "10", false)["error"], "No valid pixels");
    let extreme = d.path().join("extreme.tif");
    fixture(&extreme, 4326, vec![1e12; 4], (2, 2), 1., 0.);
    assert_eq!(
        invoke(&extreme, "1", "1", false)["error"],
        "Contour elevation/interval ratio too large"
    );
}
