use gdal::{
    raster::Buffer,
    spatial_ref::{AxisMappingStrategy, SpatialRef},
    Dataset, DriverManager,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
fn fixture(path: &Path, nodata: bool) {
    let ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, 12, 8, 2)
        .unwrap();
    for band in 1..=2 {
        let mut b = ds.rasterband(band).unwrap();
        if nodata {
            b.set_no_data_value(Some(-9999.)).unwrap();
        }
        let mut pixels = Buffer::new(
            (12, 8),
            (0..96)
                .map(|i| {
                    if nodata && i % 17 == 0 {
                        -9999.
                    } else {
                        (i + band * 100) as f64 / 3.
                    }
                })
                .collect(),
        );
        b.write((0, 0), (12, 8), &mut pixels).unwrap();
    }
    ds.close().unwrap()
}
fn controls(epsg: i64, noisy: bool) -> Value {
    let geo = match epsg {
        4326 => [106.65, 0.000021, 0.000003, 10.75, 0.000002, -0.000023],
        3857 => [11800000., 2.1, 0.35, 1200000., 0.27, -2.3],
        // VN-2000 / TM-3 105-45 easting and northing in Ho Chi Minh City.
        _ => [600000., 2.1, 0.35, 1200000., 0.27, -2.3],
    };
    let p = [
        [0., 0.],
        [12., 0.],
        [12., 8.],
        [0., 8.],
        [6., 3.],
        [2.5, 6.],
    ];
    json!(p
        .into_iter()
        .enumerate()
        .map(|(i, [x, y])| {
            let noise = if noisy && i == 4 {
                if epsg == 4326 {
                    0.000001
                } else {
                    0.12
                }
            } else {
                0.
            };
            [
                x,
                y,
                geo[0] + x * geo[1] + y * geo[2] + noise,
                geo[3] + x * geo[4] + y * geo[5] - noise / 2.,
            ]
        })
        .collect::<Vec<_>>())
}
fn request(source: &Path, epsg: i64, warp: &str, noisy: bool) -> Value {
    json!({"mode":"solve","source_sha256":format!("{:x}",Sha256::digest(fs::read(source).unwrap())),"epsg":epsg,"points":controls(epsg,noisy),"warp":warp})
}
fn invoke(source: &Path, cfg: &Path, output: &Path, success: bool) -> Value {
    let result = Command::new(WORKER)
        .args(["--solve"])
        .arg(source)
        .arg(cfg)
        .arg(output)
        .output()
        .unwrap();
    let response: Value = serde_json::from_slice(&result.stdout).unwrap_or_else(|e| {
        panic!(
            "native reply {e}: {}",
            String::from_utf8_lossy(&result.stdout)
        )
    });
    assert_eq!(result.status.success(), success, "{response}");
    response
}
fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} != {b} (tol {tolerance})")
}
fn same_numbers(a: &Value, b: &Value, tol: f64) {
    if let (Some(x), Some(y)) = (a.as_array(), b.as_array()) {
        assert_eq!(x.len(), y.len());
        for (a, b) in x.iter().zip(y) {
            same_numbers(a, b, tol)
        }
    } else {
        near(a.as_f64().unwrap(), b.as_f64().unwrap(), tol)
    }
}
fn compare_pixels(a: &Dataset, b: &Dataset, tol: f64) {
    assert_eq!(a.raster_size(), b.raster_size());
    assert_eq!(a.raster_count(), b.raster_count());
    for i in 1..=a.raster_count() {
        let x = a.rasterband(i).unwrap();
        let y = b.rasterband(i).unwrap();
        assert_eq!(x.no_data_value(), y.no_data_value());
        assert_eq!(x.band_type(), y.band_type());
        let ma = x.open_mask_band().unwrap().read_band_as::<u8>().unwrap();
        let mb = y.open_mask_band().unwrap().read_band_as::<u8>().unwrap();
        assert_eq!(ma.data(), mb.data());
        let pa = x.read_band_as::<f64>().unwrap();
        let pb = y.read_band_as::<f64>().unwrap();
        for (a, b) in pa.data().iter().zip(pb.data()) {
            near(*a, *b, tol)
        }
    }
}
#[test]
fn solve_copies_bands_without_changing_source_and_warps_both_resamplers() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("source.tif");
    fixture(&input, true);
    let original = fs::read(&input).unwrap();
    for code in [3857, 4326, 9210] {
        for method in ["none", "nearest", "bilinear"] {
            let cfg = d.path().join("request.json");
            let out = d.path().join(format!("{code}-{method}.tif"));
            fs::write(&cfg, request(&input, code, method, false).to_string()).unwrap();
            let result = invoke(&input, &cfg, &out, true);
            assert_eq!(result["epsg"], code);
            assert_eq!(result["persisted"], false);
            assert_eq!(result["redundant"], true);
            assert!(result["pixel_rms"].as_f64().unwrap() < 1e-7);
            let solved = Dataset::open(&out).unwrap();
            let mut ref_srs = SpatialRef::from_epsg(code as u32).unwrap();
            ref_srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
            let mut actual = solved.spatial_ref().unwrap();
            actual.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
            assert_eq!(actual, ref_srs);
            if method == "none" {
                assert_eq!(solved.raster_size(), (12, 8));
                compare_pixels(&solved, &Dataset::open(&input).unwrap(), 0.);
                same_numbers(
                    &json!(solved.geo_transform().unwrap()),
                    &result["transform"],
                    1e-12,
                );
            } else {
                let geo = solved.geo_transform().unwrap();
                assert_eq!(geo[2], 0.);
                assert_eq!(geo[4], 0.);
                assert!(geo[1] > 0. && geo[5] < 0.);
                assert_eq!(result["warp"]["method"], method);
                assert_eq!(solved.raster_count(), 2);
                assert_eq!(solved.rasterband(1).unwrap().no_data_value(), Some(-9999.));
                same_numbers(&json!(geo), &result["warp"]["transform"], 1e-9);
            }
            assert_eq!(fs::read(&input).unwrap(), original);
        }
    }
}
#[test]
fn rejects_stale_checksum_degenerate_controls_invalid_domains_and_unsafe_warp() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("source.tif");
    fixture(&src, true);
    let cfg = d.path().join("request.json");
    let out = d.path().join("output.tif");
    let valid = request(&src, 4326, "none", false);
    for (field, value, message) in [
        (
            "source_sha256",
            json!("0".repeat(64)),
            "Source checksum does not match preview",
        ),
        (
            "epsg",
            json!(5773),
            "Use a projected or geographic EPSG CRS",
        ),
        (
            "points",
            json!([[0, 0, 106, 10], [0, 0, 106, 10], [12, 8, 107, 11]]),
            "Pixel coordinates must be unique and inside the raster",
        ),
        (
            "points",
            json!([[0, 0, 106, 10], [6, 4, 106.1, 10.1], [12, 8, 106.2, 10.2]]),
            "Collinear or poorly distributed control points",
        ),
        (
            "points",
            json!([[0, 0, 106, 10], [12, 0, 106.1, 10], [0, 8, 106, 10]]),
            "Degenerate affine transform",
        ),
        (
            "points",
            json!([[0, 0, 181, 10], [12, 0, 106.1, 10], [0, 8, 106, 10.1]]),
            "Control point outside supported CRS domain",
        ),
        (
            "points",
            json!([
                [0, 0, 106, 10],
                [12, 0, 106.1, 10],
                [0, 8, 106, 10.1],
                [true, 3, 106, 10]
            ]),
            "Invalid control point",
        ),
        ("warp", json!("cubic"), "Unsupported warp method"),
    ] {
        let mut data = valid.clone();
        data[field] = value;
        fs::write(&cfg, data.to_string()).unwrap();
        assert_eq!(invoke(&src, &cfg, &out, false)["error"], message);
        assert!(!out.exists());
    }
    let source_no_nodata = d.path().join("nomask.tif");
    fixture(&source_no_nodata, false);
    fs::write(
        &cfg,
        request(&source_no_nodata, 4326, "nearest", false).to_string(),
    )
    .unwrap();
    assert_eq!(invoke(&source_no_nodata,&cfg,&out,false)["error"],"North-up warp requires equal finite NoData, homogeneous bands and no custom masks or palettes");
    assert!(!out.exists());
    fs::write(&cfg, valid.to_string()).unwrap();
    fs::write(&out, b"do not overwrite").unwrap();
    assert_eq!(
        invoke(&src, &cfg, &out, false)["error"],
        "Output must be a new staged file"
    );
    assert_eq!(fs::read(&out).unwrap(), b"do not overwrite");
}
/// A gently curved VN-2000 / UTM 48N mapping: exact for order 2 and 3, not for affine.
fn curved(x: f64, y: f64) -> [f64; 2] {
    [
        600000. + 2. * x + 0.3 * y + 0.01 * x * x,
        1200000. + 0.2 * x - 2. * y + 0.02 * x * y,
    ]
}
/// 12x8 single band of 4x4 blocks numbered 1..=6, so a warp misplaced by under
/// two pixels still reads the right block at each block centre.
fn blocks(path: &Path) {
    let ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, 12, 8, 1)
        .unwrap();
    {
        let mut b = ds.rasterband(1).unwrap();
        b.set_no_data_value(Some(-9999.)).unwrap();
        let values = (0..96).map(|i| (1 + (i % 12) / 4 + 3 * (i / 48)) as f64);
        b.write((0, 0), (12, 8), &mut Buffer::new((12, 8), values.collect()))
            .unwrap();
    }
    ds.close().unwrap()
}
fn model_request(source: &Path, model: &str, warp: &str, count: usize) -> Value {
    let points: Vec<_> = [0., 4., 8., 12.]
        .into_iter()
        .flat_map(|x| [0., 2.5, 5.5, 8.].map(|y| [x, y]))
        .take(count)
        .map(|[x, y]| {
            let [gx, gy] = curved(x, y);
            [x, y, gx, gy]
        })
        .collect();
    json!({"mode":"solve","source_sha256":format!("{:x}",Sha256::digest(fs::read(source).unwrap())),"epsg":3405,"model":model,"points":points,"warp":warp})
}
#[test]
fn polynomial_and_spline_models_fit_curved_controls_and_warp_north_up() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("blocks.tif");
    blocks(&src);
    let cfg = d.path().join("request.json");
    let solve = |model: &str, warp: &str| {
        let out = d.path().join(format!("{model}-{warp}.tif"));
        fs::write(&cfg, model_request(&src, model, warp, 16).to_string()).unwrap();
        let result = invoke(&src, &cfg, &out, true);
        assert_eq!(result["model"], model);
        assert_eq!(result["epsg"], 3405);
        assert_eq!(result["redundant"], model != "tps");
        (result, out)
    };
    let (affine, _) = solve("affine", "none");
    assert!(affine["transform"].is_array());
    let affine_rms = affine["rms"].as_f64().unwrap();
    assert!(
        affine_rms > 0.05,
        "affine cannot follow the curve: {affine}"
    );
    for (model, metres, pixels) in [
        ("poly2", 1e-4, 0.1),
        ("poly3", 1e-4, 0.1),
        ("tps", 1e-3, 1e-3),
    ] {
        let (result, out) = solve(model, "nearest");
        assert!(result["transform"].is_null());
        assert!(result["rms"].as_f64().unwrap() < metres, "{result}");
        assert!(result["pixel_rms"].as_f64().unwrap() < pixels, "{result}");
        assert!(result["rms"].as_f64().unwrap() * 100. < affine_rms);
        assert_eq!(result["residuals"].as_array().unwrap().len(), 16);
        let warped = Dataset::open(&out).unwrap();
        let mut srs = warped.spatial_ref().unwrap();
        srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        let mut expected = SpatialRef::from_epsg(3405).unwrap();
        expected.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        assert_eq!(srs, expected);
        let geo = warped.geo_transform().unwrap();
        assert_eq!((geo[2], geo[4]), (0., 0.));
        same_numbers(&json!(geo), &result["warp"]["transform"], 1e-9);
        let band = warped.rasterband(1).unwrap().read_band_as::<f64>().unwrap();
        let (w, h) = warped.raster_size();
        for (col, row) in [(2., 2.), (6., 2.), (10., 2.), (2., 6.), (6., 6.), (10., 6.)] {
            let [x, y] = curved(col, row);
            let (i, j) = (
                ((x - geo[0]) / geo[1]).floor() as usize,
                ((y - geo[3]) / geo[5]).floor() as usize,
            );
            assert!(i < w && j < h);
            let block = 1. + (col / 4.).floor() + 3. * (row / 4.).floor();
            assert_eq!(band.data()[j * w + i], block, "{model} at {col},{row}");
        }
    }
    let out = d.path().join("rejected.tif");
    for (model, warp, count, message) in [
        (
            "poly3",
            "nearest",
            9,
            "Use 10–32 control points for this model",
        ),
        (
            "poly2",
            "nearest",
            5,
            "Use 6–32 control points for this model",
        ),
        (
            "poly2",
            "none",
            16,
            "Polynomial and spline models require a north-up warp",
        ),
        ("poly4", "nearest", 16, "Unsupported georeference model"),
    ] {
        fs::write(&cfg, model_request(&src, model, warp, count).to_string()).unwrap();
        assert_eq!(invoke(&src, &cfg, &out, false)["error"], message);
        assert!(!out.exists());
    }
    let mut line = model_request(&src, "poly2", "nearest", 16);
    line["points"] = json!((0..6)
        .map(|i| {
            let [x, y] = curved(2. * i as f64, 0.);
            [2. * i as f64, 0., x, y]
        })
        .collect::<Vec<_>>());
    fs::write(&cfg, line.to_string()).unwrap();
    assert_eq!(
        invoke(&src, &cfg, &out, false)["error"],
        "Collinear or poorly distributed control points"
    );
    assert!(!out.exists());
}
