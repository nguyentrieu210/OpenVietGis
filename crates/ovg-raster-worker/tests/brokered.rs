//! SPEC 103 FR-004: a multi-GB cloud GeoTIFF is published from its finest overview within the
//! pixel budget, reading only bounded ranges through the parent broker. The result must equal
//! the existing local `--store` pipeline on the same level, pixel for pixel.
use gdal::raster::{Buffer, RasterCreationOptions};
use gdal::spatial_ref::SpatialRef;
use gdal::{Dataset, DatasetOptions, DriverManager, GdalOpenFlags};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");
const GEO: [f64; 6] = [600000., 0.1, 0., 1200000., 0., -0.1];
const LEVEL: (usize, usize) = (3000, 1500);

fn pattern() -> Vec<u8> {
    (0..LEVEL.0 * LEVEL.1)
        .map(|i| if i % LEVEL.0 < LEVEL.0 / 2 { 10 } else { 200 })
        .collect()
}

fn config(root: &Path) -> std::path::PathBuf {
    fs::create_dir(root).unwrap();
    let path = root.join("config.json");
    let cfg = json!({"formula":null,"clip":null,"third":"-","band_c":3,"factor":null,
        "resampling":null,"sentinel_baseline":null,"params":null});
    fs::write(&path, cfg.to_string()).unwrap();
    path
}

/// Serve the worker's range requests from `object`, as the API does from the pinned object.
/// Returns the final JSON, success, bytes fetched, request count and the highest byte read.
fn brokered(object: &Path, method: &str, root: &Path) -> (Value, bool, u64, u32, u64) {
    let config = config(root);
    let size = fs::metadata(object).unwrap().len();
    let mut child = Command::new(WORKER)
        .arg("--store-brokered")
        .arg(size.to_string())
        .arg("-")
        .arg(method)
        .args(["1", "2"])
        .arg(root)
        .arg(&config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut out, mut input) = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let mut file = fs::File::open(object).unwrap();
    let (mut fetched, mut requests, mut highest) = (0u64, 0u32, 0u64);
    loop {
        let mut tag = [0u8; 1];
        out.read_exact(&mut tag).unwrap();
        if tag[0] == b'J' {
            break;
        }
        assert_eq!(tag[0], b'R', "only range requests precede the result");
        let mut frame = [0u8; 12];
        out.read_exact(&mut frame).unwrap();
        let offset = u64::from_le_bytes(frame[..8].try_into().unwrap());
        let length = u32::from_le_bytes(frame[8..].try_into().unwrap());
        assert!(
            length > 0 && length <= 1 << 20 && offset + u64::from(length) <= size,
            "bounded range {offset}+{length} of {size}"
        );
        let mut data = vec![0; length as usize];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut data).unwrap();
        input.write_all(&length.to_le_bytes()).unwrap();
        input.write_all(&data).unwrap();
        input.flush().unwrap();
        fetched += u64::from(length);
        requests += 1;
        highest = highest.max(offset + u64::from(length));
    }
    let mut rest = Vec::new();
    out.read_to_end(&mut rest).unwrap();
    let ok = child.wait().unwrap().success();
    let value = serde_json::from_slice(&rest)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&rest)));
    (value, ok, fetched, requests, highest)
}

fn local(source: &Path, method: &str, root: &Path) -> Value {
    let config = config(root);
    let reply = Command::new(WORKER)
        .arg("--store")
        .arg(source)
        .arg("-")
        .arg(method)
        .args(["1", "2"])
        .arg(root)
        .arg(&config)
        .output()
        .unwrap();
    assert!(
        reply.status.success(),
        "{}",
        String::from_utf8_lossy(&reply.stdout)
    );
    serde_json::from_slice(&reply.stdout).unwrap()
}

fn create(path: &Path, size: (usize, usize), geo: [f64; 6], sparse: bool) -> Dataset {
    let mut options = vec!["TILED=YES", "COMPRESS=DEFLATE", "BIGTIFF=YES"];
    if sparse {
        options.push("SPARSE_OK=TRUE");
    }
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type_with_options::<u8, _>(
            path,
            size.0,
            size.1,
            1,
            &RasterCreationOptions::from_iter(options),
        )
        .unwrap();
    ds.set_geo_transform(&geo).unwrap();
    ds.set_spatial_ref(&SpatialRef::from_epsg(32648).unwrap())
        .unwrap();
    ds
}

#[cfg(target_os = "linux")]
#[test]
fn multi_gb_sparse_bigtiff_publishes_its_overview_through_bounded_ranges() {
    use std::os::unix::fs::MetadataExt;
    let temp = tempfile::tempdir().unwrap();
    let object = temp.path().join("object.tif");
    // 96 000 × 48 000 px at 0.1 m (4.3 GiB of pixels); only overview 4 (1/32) holds data.
    gdal::config::set_config_option("SPARSE_OK_OVERVIEW", "ON").unwrap();
    let mut ds = create(&object, (96_000, 48_000), GEO, true);
    ds.build_overviews("NONE", &[2, 4, 8, 16, 32, 64], &[])
        .unwrap();
    ds.close().unwrap();
    // A sparse hole first, so the level's tiles and directories land past 4 GiB (BigTIFF).
    fs::OpenOptions::new()
        .write(true)
        .open(&object)
        .unwrap()
        .set_len(5 << 30)
        .unwrap();
    let ds = Dataset::open_ex(
        &object,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE | GdalOpenFlags::GDAL_OF_RASTER,
            ..Default::default()
        },
    )
    .unwrap();
    {
        let band = ds.rasterband(1).unwrap();
        let mut level = band.overview(4).unwrap();
        assert_eq!(level.size(), LEVEL);
        level
            .write((0, 0), LEVEL, &mut Buffer::new(LEVEL, pattern()))
            .unwrap();
    }
    ds.close().unwrap();
    let meta = fs::metadata(&object).unwrap();
    assert!(meta.len() > 5 << 30, "logical object above 5 GiB");
    assert!(
        meta.blocks() * 512 < 64 << 20,
        "fixture stays sparse on disk"
    );

    let (value, ok, fetched, requests, highest) =
        brokered(&object, "band", &temp.path().join("brokered"));
    assert!(ok, "{value}");
    assert_eq!(
        value["source_raster"],
        json!({"width":96000,"height":48000,"overview_level":4,"published_size":[3000,1500]})
    );
    assert!(highest > 1 << 32, "read the level's tiles past 4 GiB");
    assert!(
        fetched < 32 << 20 && requests < 4096,
        "{fetched} bytes in {requests} ranges"
    );

    // The same level as a plain local GeoTIFF through the existing pipeline.
    let level = temp.path().join("level.tif");
    let mut geo = GEO;
    (geo[1], geo[5]) = (3.2, -3.2);
    let ds = create(&level, LEVEL, geo, false);
    ds.rasterband(1)
        .unwrap()
        .write((0, 0), LEVEL, &mut Buffer::new(LEVEL, pattern()))
        .unwrap();
    ds.close().unwrap();
    let expected = local(&level, "band", &temp.path().join("local"));
    for key in [
        "width",
        "height",
        "epsg",
        "pixel_size",
        "bounds",
        "stats",
        "legend",
        "maxzoom",
        "tiles",
    ] {
        assert_eq!(value[key], expected[key], "{key}");
    }
    assert_eq!(
        value["stats"]["valid"].as_u64(),
        Some((LEVEL.0 * LEVEL.1) as u64)
    );
    assert_eq!(
        (
            value["stats"]["min"].as_f64(),
            value["stats"]["max"].as_f64()
        ),
        (Some(10.), Some(200.))
    );
    let tiles = value["tiles"].as_array().unwrap();
    assert!(!tiles.is_empty());
    for tile in tiles {
        let name = format!("{}-{}-{}.png", tile[0], tile[1], tile[2]);
        assert_eq!(
            fs::read(temp.path().join("brokered").join(&name)).unwrap(),
            fs::read(temp.path().join("local").join(&name)).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn large_geotiff_without_overviews_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let object = temp.path().join("plain.tif");
    // 18 M px is above the 12.6 M px band budget and has no overview to fall back on.
    create(&object, (6000, 3000), GEO, true).close().unwrap();
    let (value, ok, _, _, _) = brokered(&object, "band", &temp.path().join("out"));
    assert!(!ok);
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|e| e.contains("internal overviews")),
        "{value}"
    );
}

#[test]
fn brokered_mode_publishes_only_band_or_rgb() {
    let temp = tempfile::tempdir().unwrap();
    let object = temp.path().join("small.tif");
    create(&object, (8, 8), GEO, true).close().unwrap();
    let (value, ok, fetched, _, _) = brokered(&object, "slope", &temp.path().join("out"));
    assert!(!ok && fetched == 0, "{value}");
}
