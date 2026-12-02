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
    let geo = if epsg == 4326 {
        [106.65, 0.000021, 0.000003, 10.75, 0.000002, -0.000023]
    } else {
        [11800000., 2.1, 0.35, 1200000., 0.27, -2.3]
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
    for code in [3857, 4326] {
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
            json!(5899),
            "Use 3–32 control points and EPSG:4326 or EPSG:3857",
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
#[test]
#[ignore = "requires independent Debian GDAL/NumPy Python oracle; extract the reference from the archived ref backup/085-before-python-retirement-20261202"]
fn solve_matches_reference_transform_residuals_thumbnail_and_output_pixels() {
    let oracle = std::env::var_os("OVG_GEOREF_REFERENCE").expect("reference path");
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("source.tif");
    fixture(&src, true);
    for epsg in [4326, 3857] {
        for noisy in [false, true] {
            for method in ["none", "nearest", "bilinear"] {
                let cfg = d.path().join("config.json");
                let native = d.path().join(format!("native-{epsg}-{noisy}-{method}.tif"));
                let legacy = d.path().join(format!("legacy-{epsg}-{noisy}-{method}.tif"));
                fs::write(&cfg, request(&src, epsg, method, noisy).to_string()).unwrap();
                let result = invoke(&src, &cfg, &native, true);
                let ref_out = Command::new("/usr/bin/python3")
                    .arg("-B")
                    .arg(&oracle)
                    .arg(&src)
                    .arg(&cfg)
                    .arg(&legacy)
                    .output()
                    .unwrap();
                let reference: Value = serde_json::from_slice(&ref_out.stdout).unwrap();
                assert!(ref_out.status.success(), "{reference}");
                for key in [
                    "width",
                    "height",
                    "bands",
                    "source_sha256",
                    "png",
                    "persisted",
                    "epsg",
                    "redundant",
                ] {
                    assert_eq!(result[key], reference[key], "{key}")
                }
                for key in ["transform", "residuals", "rms"] {
                    same_numbers(
                        &result[key],
                        &reference[key],
                        if epsg == 4326 { 1e-10 } else { 1e-7 },
                    )
                }
                same_numbers(&result["corners"], &reference["corners"], 1e-10);
                for key in ["pixel_residuals", "pixel_rms"] {
                    same_numbers(&result[key], &reference[key], 1e-7)
                }
                if method != "none" {
                    for key in ["method", "width", "height"] {
                        assert_eq!(
                            result["warp"][key], reference["warp"][key],
                            "{epsg} {noisy} {method} {key}"
                        )
                    }
                    same_numbers(
                        &result["warp"]["transform"],
                        &reference["warp"]["transform"],
                        1e-7,
                    );
                }
                compare_pixels(
                    &Dataset::open(native).unwrap(),
                    &Dataset::open(legacy).unwrap(),
                    if method == "bilinear" { 1e-6 } else { 0. },
                );
            }
        }
    }
}
