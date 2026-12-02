use gdal::{
    raster::Buffer,
    spatial_ref::{AxisMappingStrategy, SpatialRef},
    DriverManager,
};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
const ND: f64 = -9999.;

fn fixture(
    path: &Path,
    size: (usize, usize),
    pixels: Vec<f64>,
    geo: [f64; 6],
    epsg: u32,
    mask: Option<Vec<u8>>,
) {
    gdal::config::set_config_option("GDAL_TIFF_INTERNAL_MASK", "YES").unwrap();
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, size.0, size.1, 1)
        .unwrap();
    ds.set_geo_transform(&geo).unwrap();
    let mut srs = SpatialRef::from_epsg(epsg).unwrap();
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    ds.set_spatial_ref(&srs).unwrap();
    let mut band = ds.rasterband(1).unwrap();
    band.set_no_data_value(Some(ND)).unwrap();
    band.set_scale(2.).unwrap();
    band.set_offset(10.).unwrap();
    band.write((0, 0), size, &mut Buffer::new(size, pixels))
        .unwrap();
    if let Some(mask) = mask {
        band.create_mask_band(true).unwrap();
        band.open_mask_band()
            .unwrap()
            .write((0, 0), size, &mut Buffer::new(size, mask))
            .unwrap();
    }
    ds.close().unwrap();
}

fn polygon(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!({"type":"Polygon","coordinates":[[[x0,y0],[x1,y0],[x1,y1],[x0,y1],[x0,y0]]]})
}

fn invoke(source: &Path, config: &Path, band: &str, zones: Value, ok: bool) -> Value {
    fs::write(config, json!({"zones":zones}).to_string()).unwrap();
    let out = Command::new(WORKER)
        .arg("--zonal")
        .arg(source)
        .arg(band)
        .arg(config)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        out.status.success(),
        ok,
        "{value}; {}",
        String::from_utf8_lossy(&out.stderr)
    );
    value
}

#[test]
fn zonal_reports_masked_scaled_values_holes_and_disjoint_polygons() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("data.tif");
    let cfg = dir.path().join("config.json");
    fixture(
        &src,
        (4, 3),
        vec![1., 2., 3., 4., 5., ND, 7., 8., 9., 10., 11., 12.],
        [106., 0.01, 0., 11., 0., -0.01],
        4326,
        Some(vec![
            255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 255,
        ]),
    );
    let original = fs::read(&src).unwrap();
    let full = polygon(106., 10.97, 106.04, 11.);
    let mut hole = full.clone();
    hole["coordinates"]
        .as_array_mut()
        .unwrap()
        .push(polygon(106.01, 10.98, 106.03, 10.99)["coordinates"][0].clone());
    let multipolygon = json!({"type":"MultiPolygon","coordinates":[
        polygon(106.,10.99,106.01,11.)["coordinates"],
        polygon(106.03,10.97,106.04,10.98)["coordinates"]
    ]});
    let zones = json!([
        {"label":"Cả lô","geometry":full},
        {"label":"Lỗ","geometry":hole},
        {"label":"Hai vùng","geometry":multipolygon},
        {"label":"Ngoài","geometry":polygon(110.,10.,111.,11.)},
        {"label":"NoData","geometry":polygon(106.01,10.98,106.02,10.99)}
    ]);
    let result = invoke(&src, &cfg, "1", zones, true);
    let z = result["zones"].as_array().unwrap();
    assert_eq!(result["method"], "zonal");
    assert_eq!(z[0]["label"], "Cả lô");
    assert_eq!(z[0]["valid"], 10);
    assert_eq!(z[0]["nodata"], 2);
    assert_eq!(z[0]["min"], 12.);
    assert_eq!(z[0]["max"], 34.);
    assert_eq!(z[0]["sum"], 228.);
    assert!((z[0]["mean"].as_f64().unwrap() - 22.8).abs() < 1e-12);
    assert_eq!(z[1]["valid"], 9);
    assert_eq!(z[1]["nodata"], 1);
    assert_eq!(z[1]["sum"], 204.);
    assert_eq!(z[2]["valid"], 2);
    assert_eq!(z[2]["sum"], 46.);
    assert_eq!(z[3]["valid"], 0);
    assert_eq!(z[3]["nodata"], 0);
    assert!(z[3]["mean"].is_null());
    assert_eq!(z[4]["valid"], 0);
    assert_eq!(z[4]["nodata"], 1);
    assert!(z[4]["sum"].is_null());
    assert_eq!(fs::read(src).unwrap(), original);
}

#[test]
fn zonal_rejects_invalid_geometry_labels_bands_and_limits() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("source.tif");
    let cfg = d.path().join("config.json");
    fixture(
        &src,
        (2, 2),
        vec![1., 2., 3., 4.],
        [106., 0.01, 0., 11., 0., -0.01],
        4326,
        None,
    );
    let valid = polygon(106., 10.98, 106.02, 11.);
    let cases = [
        (json!([]), "1", "Provide 1–100 zones"),
        (
            json!([{"label":"","geometry":valid}]),
            "1",
            "Invalid zone label",
        ),
        (
            json!([{"label":"x","geometry":valid}]),
            "2",
            "Band index outside raster",
        ),
        (
            json!([{"label":"x","geometry":{"type":"Point","coordinates":[106.,11.]}}]),
            "1",
            "Clip must be WGS84 Polygon/MultiPolygon GeoJSON geometry",
        ),
        (
            json!([{"label":"x","geometry":{"type":"Polygon","coordinates":[[[106.,11.],[106.01,11.],[106.01,10.99],[106.,10.99]]]}}]),
            "1",
            "Polygon rings must be closed",
        ),
        (
            json!([{"label":"x","geometry":polygon(-179.,10.,179.,11.)}]),
            "1",
            "Clip must not cross antimeridian",
        ),
        (
            json!([{"label":"x","geometry":polygon(106.,86.,107.,87.)}]),
            "1",
            "Clip coordinates must be WGS84 longitude, latitude",
        ),
    ];
    for (zones, band, expected) in cases {
        assert_eq!(invoke(&src, &cfg, band, zones, false)["error"], expected);
    }
}

#[test]
fn zonal_preserves_blockwise_reduction_across_512_pixel_boundaries() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("source.tif");
    let cfg = d.path().join("config.json");
    let size = (517, 3);
    let pixels = (0..size.0 * size.1)
        .map(|i| (i % 17) as f64)
        .collect::<Vec<_>>();
    let physical = pixels.iter().map(|v| v * 2. + 10.).collect::<Vec<_>>();
    let expected = physical.iter().sum::<f64>();
    fixture(
        &src,
        size,
        pixels,
        [106., 0.0001, 0., 11., 0., -0.0001],
        4326,
        None,
    );
    let value = invoke(
        &src,
        &cfg,
        "1",
        json!([{"label":"block","geometry":polygon(106.,10.9997,106.0517,11.)}]),
        true,
    );
    assert_eq!(value["zones"][0]["valid"], size.0 * size.1);
    assert_eq!(value["zones"][0]["sum"], expected);
}

#[test]
#[ignore = "requires the pinned Python/GDAL persistent raster reference; extract the reference from the archived ref backup/085-before-python-retirement-20261202"]
fn zonal_matches_reference_for_projected_rasters_and_multiple_zones() {
    use gdal::spatial_ref::CoordTransform;
    let oracle = std::env::var_os("OVG_ZONAL_REFERENCE").expect("reference worker path");
    let d = tempfile::tempdir().unwrap();
    for (epsg, geo, size, empty) in [
        (4326, [106.6, 0.0001, 0., 10.8, 0., -0.0001], (13, 9), false),
        (
            3857,
            [11800000., 10., 0., 1200010., 0., -10.],
            (13, 9),
            false,
        ),
        (32648, [680000., 2., 0., 1200000., 0., -2.], (517, 9), false),
        (
            32748,
            [680000., 2., 0., 8200000., 0., -2.],
            (13, 515),
            false,
        ),
        (4326, [106.6, 0.0001, 0., 10.8, 0., -0.0001], (13, 9), true),
    ] {
        let src = d.path().join(format!("{epsg}-{empty}.tif"));
        let cfg = d.path().join("config.json");
        let (w, h) = size;
        let mut values = (0..w * h).map(|i| (i % 46) as f64).collect::<Vec<_>>();
        values[w + 3] = ND;
        values[2 * w + 4] = f64::NAN;
        if empty {
            values.fill(ND);
        }
        let mut mask = vec![255; w * h];
        for y in 3..5 {
            for x in 2..4 {
                mask[y * w + x] = 0;
            }
        }
        fixture(&src, size, values, geo, epsg, Some(mask));
        let original = fs::read(&src).unwrap();
        let mut from = SpatialRef::from_epsg(epsg).unwrap();
        let mut to = SpatialRef::from_epsg(4326).unwrap();
        from.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        to.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        let tr = CoordTransform::new(&from, &to).unwrap();
        let ring = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let mut xs = [x0, x1, x1, x0, x0].map(|x| geo[0] + x * geo[1]);
            let mut ys = [y0, y0, y1, y1, y0].map(|y| geo[3] + y * geo[5]);
            tr.transform_coords(&mut xs, &mut ys, &mut []).unwrap();
            xs.into_iter()
                .zip(ys)
                .map(|(x, y)| [x, y])
                .collect::<Vec<_>>()
        };
        let (w, h) = (w as f64, h as f64);
        let zones = json!([
            {"label":"Cả lô","geometry":{"type":"Polygon","coordinates":[ring(-1.,-1.,w+1.,h+1.)]}},
            {"label":"Lỗ","geometry":{"type":"Polygon","coordinates":[ring(0.,0.,w,h),ring(2.,2.,4.,4.)]}},
            {"label":"Rời","geometry":{"type":"MultiPolygon","coordinates":[[ring(0.,0.,1.,1.)],[ring(w-1.,h-1.,w,h)]]}},
            {"label":"Ngoài","geometry":{"type":"Polygon","coordinates":[ring(w+20.,h+20.,w+30.,h+30.)]}},
            {"label":"ND","geometry":{"type":"Polygon","coordinates":[ring(3.,1.,4.,2.)]}}
        ]);
        let native = invoke(&src, &cfg, "1", zones, true);
        let old = Command::new("/usr/bin/python3")
            .arg(&oracle)
            .arg(&src)
            .args(["-", "zonal", "1", "1"])
            .arg(d.path())
            .arg(&cfg)
            .env("OVG_RASTER_PERSIST", "1")
            .output()
            .unwrap();
        assert!(
            old.status.success(),
            "{}",
            String::from_utf8_lossy(&old.stderr)
        );
        let reference: Value = serde_json::from_slice(&old.stdout).unwrap();
        assert_eq!(native, reference, "EPSG:{epsg}, empty:{empty}");
        assert_eq!(fs::read(&src).unwrap(), original);
    }
}
