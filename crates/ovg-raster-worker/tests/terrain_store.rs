//! Stored terrain, CRS, raster-vector and report methods on small synthetic grids with
//! known answers.
use gdal::{
    raster::{Buffer, ColorInterpretation, GdalDataType},
    spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef},
    Dataset, DriverManager,
};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
const ND: f64 = -9999.;
const UTM: u32 = 32648;

fn srs(code: u32) -> SpatialRef {
    let mut s = SpatialRef::from_epsg(code).unwrap();
    s.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    s
}

/// Single-band DEM, row-major `values`, NoData -9999.
fn dem(path: &Path, code: u32, geo: [f64; 6], size: (usize, usize), values: Vec<f64>) {
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f64, _>(path, size.0, size.1, 1)
        .unwrap();
    ds.set_geo_transform(&geo).unwrap();
    ds.set_spatial_ref(&srs(code)).unwrap();
    let mut band = ds.rasterband(1).unwrap();
    band.set_no_data_value(Some(ND)).unwrap();
    band.write((0, 0), size, &mut Buffer::new(size, values))
        .unwrap();
}

/// `z(col, row)` on a `size` grid of `gsd` metre cells in UTM 48N.
fn surface(
    path: &Path,
    gsd: f64,
    size: (usize, usize),
    z: impl Fn(usize, usize) -> f64,
) -> [f64; 6] {
    let geo = [680000., gsd, 0., 1200000., 0., -gsd];
    let values = (0..size.0 * size.1)
        .map(|i| z(i % size.0, i / size.0))
        .collect();
    dem(path, UTM, geo, size, values);
    geo
}

fn store(
    src: &Path,
    second: Option<&Path>,
    method: &str,
    params: Value,
    root: &Path,
    ok: bool,
) -> Value {
    fs::create_dir(root).unwrap();
    let config = root.join("config.json");
    fs::write(&config, json!({ "params": params }).to_string()).unwrap();
    let reply = Command::new(WORKER)
        .arg("--store")
        .arg(src)
        .arg(second.unwrap_or(Path::new("-")))
        .arg(method)
        .args(["1", "1"])
        .arg(root)
        .arg(&config)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&reply.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&reply.stderr)));
    assert_eq!(reply.status.success(), ok, "{method}: {value}");
    value
}

fn report(flag: &str, src: &Path, params: Value, dir: &Path, ok: bool) -> Value {
    let config = dir.join(format!("{}.json", flag.trim_start_matches('-')));
    fs::write(&config, json!({ "params": params }).to_string()).unwrap();
    let reply = Command::new(WORKER)
        .arg(flag)
        .arg(src)
        .arg("1")
        .arg(&config)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&reply.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&reply.stderr)));
    assert_eq!(reply.status.success(), ok, "{flag}: {value}");
    value
}

/// Stored result band and its geotransform.
fn result(root: &Path) -> (Vec<f64>, [f64; 6], (usize, usize)) {
    let ds = Dataset::open(root.join("result.tif")).unwrap();
    let values = ds
        .rasterband(1)
        .unwrap()
        .read_band_as::<f64>()
        .unwrap()
        .data()
        .to_vec();
    (values, ds.geo_transform().unwrap(), ds.raster_size())
}

fn lonlat(x: f64, y: f64) -> [f64; 2] {
    let (mut xs, mut ys) = ([x], [y]);
    CoordTransform::new(&srs(UTM), &srs(4326))
        .unwrap()
        .transform_coords(&mut xs, &mut ys, &mut [])
        .unwrap();
    [xs[0], ys[0]]
}

/// WGS84 centre of cell (col, row).
fn centre(geo: [f64; 6], col: usize, row: usize) -> [f64; 2] {
    lonlat(
        geo[0] + (col as f64 + 0.5) * geo[1],
        geo[3] + (row as f64 + 0.5) * geo[5],
    )
}

fn close(v: &Value, expected: f64, tolerance: f64) {
    let v = v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"));
    assert!((v - expected).abs() <= tolerance, "{v} != {expected}");
}

#[test]
fn vn2000_crs_and_reprojection() {
    let t = tempfile::tempdir().unwrap();
    for code in [3405, 9210] {
        let src = t.path().join(format!("vn{code}.tif"));
        dem(
            &src,
            code,
            [500000., 10., 0., 1200050., 0., -10.],
            (6, 5),
            vec![5.; 30],
        );
        let v = store(
            &src,
            None,
            "slope",
            json!({}),
            &t.path().join(format!("slope{code}")),
            true,
        );
        assert_eq!(v["epsg"], code);
        close(&v["stats"]["max"], 0., 1e-9);
    }
    let geographic = t.path().join("vn4756.tif");
    dem(
        &geographic,
        4756,
        [105.8, 0.0001, 0., 21., 0., -0.0001],
        (6, 5),
        vec![5.; 30],
    );
    let v = store(
        &geographic,
        None,
        "band",
        json!({}),
        &t.path().join("g1"),
        true,
    );
    assert_eq!(v["epsg"], 4756);
    let v = store(
        &geographic,
        None,
        "slope",
        json!({}),
        &t.path().join("g2"),
        false,
    );
    assert_eq!(
        v["error"],
        "Terrain analysis requires projected metre DEM (at least 3×3)"
    );

    let src = t.path().join("utm.tif");
    surface(&src, 10., (6, 5), |_, _| 5.);
    for code in [4326, 3857, 3405, 9210] {
        let root = t.path().join(format!("to{code}"));
        let params = json!({"epsg":code,"resampling":"bilinear"});
        let v = store(&src, None, "reproject", params, &root, true);
        assert_eq!(v["epsg"], code);
        assert_eq!(v["details"]["source_epsg"], UTM);
        close(&v["stats"]["mean"], 5., 1e-4);
        let degrees = v["pixel_size"][0].as_f64().unwrap() < 0.01;
        assert_eq!(degrees, code == 4326);
    }
    for (i, (params, error)) in [
        (
            json!({"epsg":4326,"resampling":"spline"}),
            "Unsupported resampling method",
        ),
        (json!({"epsg":1,"resampling":"near"}), "Unknown EPSG code"),
    ]
    .into_iter()
    .enumerate()
    {
        let v = store(
            &src,
            None,
            "reproject",
            params,
            &t.path().join(format!("bad{i}")),
            false,
        );
        assert_eq!(v["error"], error);
    }
}

#[test]
fn reprojection_keeps_every_band_with_its_type_and_nodata() {
    let t = tempfile::tempdir().unwrap();
    // Without NoData, an alpha band keeps the cells outside the warped footprint empty.
    for (name, nodata, bands) in [("nodata", Some(0.), 3usize), ("alpha", None, 4)] {
        let src = t.path().join(format!("{name}.tif"));
        {
            let mut ds = DriverManager::get_driver_by_name("GTiff")
                .unwrap()
                .create_with_band_type::<u8, _>(&src, 6, 5, 3)
                .unwrap();
            ds.set_geo_transform(&[680000., 10., 0., 1200000., 0., -10.])
                .unwrap();
            ds.set_spatial_ref(&srs(UTM)).unwrap();
            for i in 1..=3 {
                let mut band = ds.rasterband(i).unwrap();
                if nodata.is_some() {
                    band.set_no_data_value(nodata).unwrap();
                }
                band.fill(10. * i as f64, None).unwrap();
            }
        }
        let root = t.path().join(name);
        let params = json!({"epsg":3405,"resampling":"near"});
        let v = store(&src, None, "reproject", params, &root, true);
        assert_eq!(v["output_bands"], bands, "{name}");
        for k in 0..3 {
            close(&v["channels"][k]["min"], 10. * (k + 1) as f64, 0.);
            close(&v["channels"][k]["max"], 10. * (k + 1) as f64, 0.);
        }
        let ds = Dataset::open(root.join("result.tif")).unwrap();
        assert_eq!(ds.raster_count(), bands);
        let band = ds.rasterband(1).unwrap();
        assert_eq!(band.band_type(), GdalDataType::UInt8);
        assert_eq!(band.no_data_value(), nodata);
        let last = ds.rasterband(bands).unwrap().color_interpretation();
        assert_eq!(last == ColorInterpretation::AlphaBand, nodata.is_none());
    }
}

#[test]
fn web_mercator_is_refused_only_for_ground_measurements() {
    let t = tempfile::tempdir().unwrap();
    // Near 105.6°E 21°N, where 100 Web Mercator metres are about 93 m on the ground.
    let src = t.path().join("mercator.tif");
    let geo = [11760000., 10., 0., 2391600., 0., -10.];
    dem(
        &src,
        3857,
        geo,
        (6, 5),
        (0..30).map(|i| (i % 6) as f64).collect(),
    );
    let refused = |v: Value| {
        let error = v["error"].as_str().unwrap();
        assert!(
            error.ends_with("reproject the DEM to VN-2000 or UTM first"),
            "{error}"
        );
    };
    for (method, params) in [("slope", json!({})), ("cut_fill", json!({"level":6}))] {
        refused(store(
            &src,
            None,
            method,
            params,
            &t.path().join(method),
            false,
        ));
    }
    let line = json!([[105.64, 21.], [105.6401, 21.]]);
    refused(report(
        "--profile",
        &src,
        json!({ "line": line }),
        t.path(),
        false,
    ));
    // Hillshade and aspect only need the cell shape.
    for method in ["hillshade", "aspect"] {
        store(&src, None, method, json!({}), &t.path().join(method), true);
    }
}

#[test]
fn horn_slope_aspect_hillshade_and_curvature() {
    let t = tempfile::tempdir().unwrap();
    // 1 m rise per metre eastward: 45° slope facing west.
    let plane = t.path().join("plane.tif");
    surface(&plane, 10., (6, 5), |col, _| 10. * col as f64);
    for (method, params, expected) in [
        ("slope", json!({}), 45.),
        ("aspect", json!({}), 270.),
        ("hillshade", json!({"azimuth":270,"altitude":45}), 255.),
        ("hillshade", json!({"azimuth":90,"altitude":45}), 0.),
        ("curvature", json!({}), 0.),
    ] {
        let root = t.path().join(format!("{method}-{}", params["azimuth"]));
        let v = store(&plane, None, method, params, &root, true);
        // Horn needs the full 3x3 window: only the 4x3 interior is valid.
        assert_eq!(v["stats"]["valid"], 12, "{method}");
        close(&v["stats"]["min"], expected, 1e-3);
        close(&v["stats"]["max"], expected, 1e-3);
    }
    let v = store(
        &plane,
        None,
        "hillshade",
        json!({"azimuth":400}),
        &t.path().join("bad-sun"),
        false,
    );
    assert_eq!(v["error"], "Parameter azimuth must be between 0 and 360");
    // z = x² + y² in metres: D = E = 1, curvature -200 (D + E) = -400.
    let bowl = t.path().join("bowl.tif");
    surface(&bowl, 1., (5, 5), |c, r| (c * c + r * r) as f64);
    let v = store(
        &bowl,
        None,
        "curvature",
        json!({}),
        &t.path().join("bowl"),
        true,
    );
    assert_eq!(v["stats"]["valid"], 9);
    close(&v["stats"]["min"], -400., 1e-6);
    close(&v["stats"]["max"], -400., 1e-6);
}

#[test]
fn d8_direction_accumulation_and_watersheds() {
    let t = tempfile::tempdir().unwrap();
    // Every row drains west to its own outlet in column 0.
    let src = t.path().join("west.tif");
    let geo = surface(&src, 10., (5, 3), |col, _| col as f64);
    let rows = |row: [f64; 5]| row.repeat(3);
    let cases = [
        ("flow_direction", json!({}), rows([0., 16., 16., 16., 16.])),
        ("flow_accumulation", json!({}), rows([5., 4., 3., 2., 1.])),
        ("watershed", json!({}), [[1.; 5], [2.; 5], [3.; 5]].concat()),
        (
            "watershed",
            json!({"pour_point":centre(geo, 2, 1),"snap_cells":0}),
            [[0.; 5], [0., 0., 1., 1., 1.], [0.; 5]].concat(),
        ),
    ];
    for (i, (method, params, expected)) in cases.into_iter().enumerate() {
        let root = t.path().join(format!("{method}{i}"));
        let v = store(&src, None, method, params, &root, true);
        assert_eq!(v["stats"]["valid"], 15);
        assert_eq!(result(&root).0, expected, "{method}");
    }
    let outside = json!({"pour_point":[100.,10.]});
    let v = store(
        &src,
        None,
        "watershed",
        outside,
        &t.path().join("out"),
        false,
    );
    assert_eq!(v["error"], "Pour point must be inside the DEM");
}

#[test]
fn viewshed_sees_flat_ground_but_not_behind_a_wall() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("wall.tif");
    let geo = surface(&src, 10., (9, 9), |col, _| if col == 6 { 100. } else { 0. });
    let params = json!({"observer":centre(geo, 4, 4),"observer_height":2});
    let root = t.path().join("viewshed");
    let v = store(&src, None, "viewshed", params, &root, true);
    assert_eq!(v["stats"]["valid"], 81);
    let (seen, _, size) = result(&root);
    assert_eq!(size, (9, 9));
    for (i, v) in seen.iter().enumerate() {
        let (col, row) = (i % 9, i / 9);
        if col <= 6 {
            assert_eq!(*v, 1., "cell {col},{row} visible");
        } else if row == 4 {
            assert_eq!(*v, 0., "cell {col},{row} behind the wall");
        }
    }
    let v = store(
        &src,
        None,
        "viewshed",
        json!({}),
        &t.path().join("none"),
        false,
    );
    assert_eq!(v["error"], "Observer point is required");
}

#[test]
fn cut_fill_against_level_and_second_dem() {
    let t = tempfile::tempdir().unwrap();
    let mut values = vec![5.; 20];
    values[3] = ND;
    let src = t.path().join("existing.tif");
    let geo = [680000., 2., 0., 1200000., 0., -2.];
    dem(&src, UTM, geo, (5, 4), values);
    let design = t.path().join("design.tif");
    dem(&design, UTM, geo, (5, 4), vec![3.; 20]);
    // 19 valid cells of 4 m².
    for (name, second, params, cut, fill, unchanged) in [
        ("fill", None, json!({"level":6}), 0., 76., 0.),
        ("cut", None, json!({"level":4}), 76., 0., 0.),
        (
            "deadband",
            None,
            json!({"level":6,"deadband_m":1.5}),
            0.,
            0.,
            76.,
        ),
        ("design", Some(design.as_path()), json!({}), 152., 0., 0.),
    ] {
        let root = t.path().join(name);
        let v = store(&src, second, "cut_fill", params, &root, true);
        let volume = &v["details"]["volume"];
        close(&volume["cut_m3"], cut, 1e-9);
        close(&volume["fill_m3"], fill, 1e-9);
        close(&volume["net_m3"], fill - cut, 1e-9);
        close(&volume["unchanged_area_m2"], unchanged, 1e-9);
        close(&volume["missing_area_m2"], 4., 1e-9);
        assert_eq!(v["stats"]["valid"], 19);
    }
    let v = store(
        &src,
        None,
        "cut_fill",
        json!({}),
        &t.path().join("none"),
        false,
    );
    assert_eq!(v["error"], "Parameter level is required");
}

#[test]
fn reclassify_table_maps_ranges_and_drops_unmatched() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("values.tif");
    surface(&src, 10., (5, 4), |c, r| (r * 5 + c) as f64);
    let classes = json!({"classes":[[0,10,1],[10,15,2]]});
    let root = t.path().join("reclass");
    let v = store(&src, None, "reclassify", classes, &root, true);
    assert_eq!(v["stats"]["valid"], 15);
    let expected: Vec<f64> = (0..20)
        .map(|n| match n {
            0..=9 => 1.,
            10..=14 => 2.,
            _ => ND,
        })
        .collect();
    assert_eq!(result(&root).0, expected);
    let bad = json!({"classes":[[5,5,1]]});
    let v = store(&src, None, "reclassify", bad, &t.path().join("bad"), false);
    assert_eq!(v["error"], "Each row needs min < max and a new value");
}

#[test]
fn rasterize_features_and_interpolate_points() {
    let t = tempfile::tempdir().unwrap();
    let none = t.path().join("unused.tif");
    let [x0, y0] = [680000., 1200000.];
    let ring = [[0., 0.], [100., 0.], [100., 100.], [0., 100.], [0., 0.]]
        .map(|[x, y]| lonlat(x0 + x, y0 + y));
    let features = json!([
        {"type":"Feature","properties":{"h":7},"geometry":{"type":"Polygon","coordinates":[ring]}},
        {"type":"Feature","properties":{"h":"text"},"geometry":{"type":"Polygon","coordinates":[ring]}}
    ]);
    let params = json!({"epsg":UTM,"pixel_size":10,"field":"h","features":features});
    let v = store(
        &none,
        None,
        "rasterize",
        params,
        &t.path().join("burn"),
        true,
    );
    assert_eq!(v["epsg"], UTM);
    assert_eq!(v["details"]["features"], 2);
    assert!(v["stats"]["valid"].as_u64().unwrap() >= 64);
    close(&v["stats"]["min"], 7., 0.);
    close(&v["stats"]["max"], 7., 0.);

    // A TIN reproduces a plane exactly inside the hull of its points.
    let plane = |x: f64, y: f64| 10. + 0.1 * (x - x0) + 0.05 * (y - y0);
    let corners = [[0., 0.], [100., 0.], [100., 100.], [0., 100.], [50., 50.]];
    let points: Vec<Value> = corners
        .iter()
        .map(|&[x, y]| {
            let [lon, lat] = lonlat(x0 + x, y0 + y);
            json!([lon, lat, plane(x0 + x, y0 + y)])
        })
        .collect();
    let root = t.path().join("tin");
    let params = json!({"epsg":UTM,"pixel_size":10,"algorithm":"tin","points":points});
    let v = store(&none, None, "interpolate", params, &root, true);
    assert!(v["stats"]["valid"].as_u64().unwrap() >= 64, "{v}");
    let (z, geo, (w, _)) = result(&root);
    for (i, z) in z.iter().enumerate().filter(|(_, z)| **z != ND) {
        let x = geo[0] + ((i % w) as f64 + 0.5) * geo[1];
        let y = geo[3] + ((i / w) as f64 + 0.5) * geo[5];
        assert!((z - plane(x, y)).abs() < 1e-3, "cell {i}: {z}");
    }
    // IDW of equal values is that value everywhere within the search radius.
    let flat: Vec<Value> = points.iter().map(|p| json!([p[0], p[1], 7])).collect();
    let params = json!({"epsg":UTM,"pixel_size":10,"algorithm":"idw","points":flat});
    let v = store(
        &none,
        None,
        "interpolate",
        params,
        &t.path().join("idw"),
        true,
    );
    close(&v["stats"]["min"], 7., 1e-5);
    close(&v["stats"]["max"], 7., 1e-5);
    let bad = json!({"epsg":4326,"pixel_size":10,"algorithm":"tin","points":points});
    let v = store(
        &none,
        None,
        "interpolate",
        bad,
        &t.path().join("bad"),
        false,
    );
    assert_eq!(v["error"], "Choose a projected EPSG CRS in metres");
}

#[test]
fn profile_streams_and_polygons_reports() {
    let t = tempfile::tempdir().unwrap();
    let plane = t.path().join("plane.tif");
    let geo = surface(&plane, 10., (6, 5), |col, _| 10. * col as f64);
    let line = json!([centre(geo, 1, 2), centre(geo, 4, 2)]);
    let v = report(
        "--profile",
        &plane,
        json!({"line":line,"step_m":7}),
        t.path(),
        true,
    );
    let points = v["points"].as_array().unwrap();
    // Chainages 0, 7, ..., 28 and the line end at 30 m; z = 10 m + chainage.
    assert_eq!(points.len(), 6);
    for (i, p) in points.iter().enumerate() {
        let d = if i == 5 { 30. } else { 7. * i as f64 };
        close(&p["distance_m"], d, 1e-4);
        close(&p["elevation_m"], 10. + d, 1e-3);
    }
    close(&v["length_m"], 30., 1e-4);
    close(&v["min_m"], 10., 1e-3);
    close(&v["max_m"], 40., 1e-3);

    let west = t.path().join("west.tif");
    surface(&west, 10., (5, 3), |col, _| col as f64);
    let v = report(
        "--streams",
        &west,
        json!({"min_area_m2":300}),
        t.path(),
        true,
    );
    let features = v["geojson"]["features"].as_array().unwrap();
    assert!(!features.is_empty());
    for f in features {
        assert_eq!(f["geometry"]["type"], "LineString");
        assert!(f["properties"]["contributing_area_m2"].as_f64().unwrap() >= 300.);
    }

    let zones = t.path().join("zones.tif");
    surface(&zones, 10., (4, 2), |col, _| if col < 2 { 1. } else { 2. });
    let v = report("--polygonize", &zones, json!({}), t.path(), true);
    let features = v["geojson"]["features"].as_array().unwrap();
    let mut values: Vec<f64> = features
        .iter()
        .map(|f| f["properties"]["value"].as_f64().unwrap())
        .collect();
    values.sort_by(f64::total_cmp);
    assert_eq!(values, [1., 2.]);
    assert_eq!(features[0]["geometry"]["type"], "Polygon");
}

#[test]
fn large_rasters_publish_more_than_192_tiles() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("large.tif");
    {
        let mut ds = DriverManager::get_driver_by_name("GTiff")
            .unwrap()
            .create_with_band_type::<f32, _>(&src, 2000, 2000, 1)
            .unwrap();
        ds.set_geo_transform(&[680000., 1., 0., 1200000., 0., -1.])
            .unwrap();
        ds.set_spatial_ref(&srs(UTM)).unwrap();
        ds.rasterband(1).unwrap().fill(5., None).unwrap();
    }
    let root = t.path().join("tiles");
    let v = store(&src, None, "band", json!({}), &root, true);
    let tiles = v["tiles"].as_array().unwrap().len();
    assert!((193..=1024).contains(&tiles), "{tiles} tiles");
    assert_eq!(v["maxzoom"], 18);
}
