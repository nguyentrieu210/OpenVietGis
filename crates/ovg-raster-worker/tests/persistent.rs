use gdal::{raster::Buffer, spatial_ref::SpatialRef, Dataset, DriverManager, Metadata};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
fn fixture(path: &Path, x: f64) {
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, 5, 4, 3)
        .unwrap();
    ds.set_geo_transform(&[x, 2., 0., 1200000., 0., -2.])
        .unwrap();
    ds.set_spatial_ref(&SpatialRef::from_epsg(32648).unwrap())
        .unwrap();
    for i in 1..=3 {
        let mut band = ds.rasterband(i).unwrap();
        band.set_no_data_value(Some(-9999.)).unwrap();
        let values = (0..20)
            .map(|n| if n == 3 { -9999. } else { (n + i) as f64 })
            .collect();
        band.write((0, 0), (5, 4), &mut Buffer::new((5, 4), values))
            .unwrap();
    }
    ds.close().unwrap();
}
fn invoke(
    src: &Path,
    second: Option<&Path>,
    method: &str,
    cfg: Value,
    root: &Path,
    ok: bool,
) -> Value {
    fs::create_dir(root).unwrap();
    let config = root.join("config.json");
    fs::write(&config, cfg.to_string()).unwrap();
    let reply = Command::new(WORKER)
        .arg("--store")
        .arg(src)
        .arg(second.unwrap_or(Path::new("-")))
        .arg(method)
        .args(["1", "2"])
        .arg(root)
        .arg(&config)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&reply.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&reply.stderr)));
    assert_eq!(reply.status.success(), ok, "{method}: {value}");
    value
}
#[test]
fn store_native_artifacts_and_nodata() {
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("source.tif");
    fixture(&src, 680000.);
    let original = fs::read(&src).unwrap();
    let other = temp.path().join("second.tif");
    fixture(&other, 680008.);
    let cases = [
        ("band", json!({})),
        ("ndvi", json!({})),
        ("ndwi", json!({})),
        ("ndbi", json!({})),
        ("calculator", json!({"formula":"B-A"})),
        ("change", json!({})),
        ("rgb", json!({"band_c":3})),
        ("slope", json!({})),
        ("aspect", json!({})),
        ("hillshade", json!({})),
        ("resample", json!({"factor":2,"resampling":"bilinear"})),
        ("mosaic", json!({})),
    ];
    for (method, cfg) in cases {
        let root = temp.path().join(method);
        let v = invoke(
            &src,
            (method == "mosaic").then_some(other.as_path()),
            method,
            cfg,
            &root,
            true,
        );
        assert_eq!(v["method"], method);
        assert_eq!(v["epsg"], 32648);
        let ds = Dataset::open(root.join("result.tif")).unwrap();
        assert_eq!(
            ds.metadata_item("LAYOUT", "IMAGE_STRUCTURE").as_deref(),
            Some("COG")
        );
        assert_eq!(ds.raster_count(), if method == "rgb" { 3 } else { 1 });
        assert_eq!(ds.rasterband(1).unwrap().no_data_value(), Some(-9999.));
        assert!(ds
            .rasterband(1)
            .unwrap()
            .read_band_as::<f32>()
            .unwrap()
            .data()
            .iter()
            .any(|v| *v != -9999.));
        if method == "calculator" {
            assert_eq!(v["stats"]["valid"], 19);
            assert_eq!(v["stats"]["mean"], 1.);
        }
        let tiles = v["tiles"].as_array().unwrap();
        assert!(!tiles.is_empty() && tiles.len() <= 192);
        let first = tiles[0].as_array().unwrap();
        let f = format!("{}-{}-{}.png", first[0], first[1], first[2]);
        let tile = Dataset::open(root.join(f)).unwrap();
        assert_eq!(tile.raster_size(), (256, 256));
        assert_eq!(tile.raster_count(), 4);
    }
    assert_eq!(fs::read(src).unwrap(), original);
}
#[test]
fn store_rejects_unsupported_inputs_and_expressions() {
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("source.tif");
    fixture(&src, 680000.);
    for (i, (method, cfg)) in [
        ("calculator", json!({"formula":"A**2"})),
        ("calculator", json!({"formula":"A/0"})),
        ("resample", json!({"factor":100,"resampling":"near"})),
        ("mosaic", json!({})),
        ("unsupported", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let root = temp.path().join(format!("bad-{i}"));
        let v = invoke(&src, None, method, cfg, &root, false);
        assert!(v["error"].is_string());
        assert!(!root.join("result.tif").exists());
    }
}
