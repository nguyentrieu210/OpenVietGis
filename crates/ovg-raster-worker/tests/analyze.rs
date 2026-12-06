use base64::{engine::general_purpose::STANDARD, Engine};
use gdal::{
    raster::Buffer,
    spatial_ref::{AxisMappingStrategy, SpatialRef},
    Dataset, DriverManager,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
const ND: f64 = -9999.;
fn fixture(
    path: &Path,
    code: u32,
    geo: [f64; 6],
    size: (usize, usize),
    bands: &[Vec<f64>],
    scales: &[(f64, f64)],
    mask: Option<Vec<u8>>,
) {
    gdal::config::set_config_option("GDAL_TIFF_INTERNAL_MASK", "YES").unwrap();
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, size.0, size.1, bands.len())
        .unwrap();
    ds.set_geo_transform(&geo).unwrap();
    let mut ref_srs = SpatialRef::from_epsg(code).unwrap();
    ref_srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    ds.set_spatial_ref(&ref_srs).unwrap();
    for (i, pixels) in bands.iter().enumerate() {
        let mut b = ds.rasterband(i + 1).unwrap();
        b.set_no_data_value(Some(ND)).unwrap();
        if let Some((scale, offset)) = scales.get(i) {
            b.set_scale(*scale).unwrap();
            b.set_offset(*offset).unwrap();
        }
        b.write((0, 0), size, &mut Buffer::new(size, pixels.clone()))
            .unwrap();
    }
    if let Some(mask) = mask {
        let mut b = ds.rasterband(1).unwrap();
        b.create_mask_band(true).unwrap();
        b.open_mask_band()
            .unwrap()
            .write((0, 0), size, &mut Buffer::new(size, mask))
            .unwrap();
    }
    ds.close().unwrap();
}
fn invoke(
    source: &Path,
    second: Option<&Path>,
    method: &str,
    a: usize,
    b: usize,
    output: &Path,
    ok: bool,
) -> Value {
    let reply = Command::new(WORKER)
        .arg("--analyze")
        .arg(source)
        .arg(second.unwrap_or(Path::new("-")))
        .arg(method)
        .arg(a.to_string())
        .arg(b.to_string())
        .arg(output)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&reply.stdout).unwrap_or_else(|e| {
        panic!(
            "native reply {e}: {}",
            String::from_utf8_lossy(&reply.stdout)
        )
    });
    assert_eq!(reply.status.success(), ok, "{method}: {json}");
    json
}
fn pixels(path: &Path) -> Vec<f64> {
    Dataset::open(path)
        .unwrap()
        .rasterband(1)
        .unwrap()
        .read_band_as::<f64>()
        .unwrap()
        .data()
        .to_vec()
}
fn near(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} != {b} ({tol})")
}
#[test]
fn band_applies_scale_offset_mask_and_nodata_before_statistics() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("source.tif");
    let out = d.path().join("result.tif");
    fixture(
        &src,
        4326,
        [106.6, 0.0001, 0., 10.8, 0., -0.0001],
        (3, 2),
        &[vec![1., ND, f64::NAN, 4., 5., 6.]],
        &[(2., 10.)],
        Some(vec![255, 255, 255, 0, 255, 255]),
    );
    let original = fs::read(&src).unwrap();
    let v = invoke(&src, None, "band", 1, 2, &out, true);
    assert_eq!(pixels(&out), vec![12., ND, ND, ND, 20., 22.]);
    assert_eq!(v["stats"]["valid"], 3);
    assert_eq!(v["stats"]["nodata"], 3);
    assert_eq!(v["stats"]["min"], 12.);
    assert_eq!(v["stats"]["max"], 22.);
    near(v["stats"]["mean"].as_f64().unwrap(), 18., 1e-12);
    near(
        v["stats"]["std"].as_f64().unwrap(),
        (56f64 / 3.).sqrt(),
        1e-12,
    );
    let png = d.path().join("preview.png");
    fs::write(&png, STANDARD.decode(v["png"].as_str().unwrap()).unwrap()).unwrap();
    let ds = Dataset::open(png).unwrap();
    assert_eq!(ds.raster_size(), (512, 512));
    assert_eq!(ds.raster_count(), 4);
    let alpha = ds.rasterband(4).unwrap().read_band_as::<u8>().unwrap();
    assert!(alpha.data().contains(&0) && alpha.data().contains(&255));
    assert_eq!(fs::read(src).unwrap(), original);
}

#[test]
fn index_rejects_zero_denominator_and_hillshade_masks_neighbours() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("index.tif");
    let dem = d.path().join("dem.tif");
    let geo = [11800000., 10., 0., 1200010., 0., -10.];
    fixture(
        &src,
        3857,
        geo,
        (3, 2),
        &[vec![8., 2., 0., ND, 1., 4.], vec![2., -2., 0., 3., ND, 4.]],
        &[],
        None,
    );
    let out = d.path().join("index-result.tif");
    let v = invoke(&src, None, "ndvi", 1, 2, &out, true);
    assert_eq!(v["stats"]["valid"], 2);
    assert_eq!(v["stats"]["nodata"], 4);
    assert_eq!(pixels(&out), vec![0.6f32 as f64, ND, ND, ND, ND, 0.]);
    // Horn uses the full 3x3 window: border cells and the window around the hole are NoData.
    let mut values = vec![5.; 49];
    values[24] = ND;
    fixture(&dem, 3857, geo, (7, 7), &[values], &[], None);
    let out = d.path().join("shade.tif");
    let v = invoke(&dem, None, "hillshade", 1, 2, &out, true);
    assert_eq!(v["stats"]["valid"], 16);
    let expected = (255. * 45f64.to_radians().sin()) as f32 as f64;
    assert!(pixels(&out).iter().all(|v| *v == ND || *v == expected));
    let shade = pixels(&out);
    for (i, v) in shade.iter().enumerate() {
        let (row, col) = (i / 7, i % 7);
        let edge = row == 0 || col == 0 || row == 6 || col == 6;
        let near_hole = (2..=4).contains(&row) && (2..=4).contains(&col);
        assert_eq!(*v == ND, edge || near_hole, "cell {i}");
    }
}

#[test]
fn rejects_incompatible_grid_band_and_unsupported_hillshade_without_output() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.tif");
    let second = d.path().join("b.tif");
    let out = d.path().join("out.tif");
    let geo = [106.65, 0.0001, 0., 10.75, 0., -0.0001];
    fixture(&src, 4326, geo, (3, 3), &[vec![1.; 9]], &[], None);
    fixture(
        &second,
        4326,
        [106.66, geo[1], 0., geo[3], 0., geo[5]],
        (3, 3),
        &[vec![2.; 9]],
        &[],
        None,
    );
    for (second, method, a, b, error) in [
        (
            Some(second.as_path()),
            "ndvi",
            1,
            1,
            "Bands must use the same CRS, extent, resolution and pixel grid",
        ),
        (None, "band", 2, 2, "Band index outside raster"),
        (
            None,
            "hillshade",
            1,
            2,
            "Hillshade requires a projected DEM in metres, at least 3×3",
        ),
        (
            Some(second.as_path()),
            "band",
            1,
            2,
            "Second file is supported for index calculations only",
        ),
        (None, "change", 1, 2, "Unsupported operation"),
    ] {
        assert_eq!(
            invoke(&src, second, method, a, b, &out, false)["error"],
            error
        );
        assert!(!out.exists());
    }
    fs::write(&out, b"keep").unwrap();
    assert_eq!(
        invoke(&src, None, "band", 1, 2, &out, false)["error"],
        "Output must be a new staged file"
    );
    assert_eq!(fs::read(out).unwrap(), b"keep");
}

#[test]
fn float32_sentinel_collision_is_masked_consistently() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("input.tif");
    let out = d.path().join("out.tif");
    fixture(
        &src,
        3857,
        [11800000., 1., 0., 1200000., 0., -1.],
        (2, 2),
        &[vec![-9999.00001, 1., 2., ND]],
        &[],
        None,
    );
    let value = invoke(&src, None, "band", 1, 2, &out, true);
    assert_eq!(value["stats"]["valid"], 2);
    assert_eq!(pixels(&out), vec![ND, 1., 2., ND]);
}
