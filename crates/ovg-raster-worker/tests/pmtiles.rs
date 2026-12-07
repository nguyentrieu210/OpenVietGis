//! SPEC 103 FR-006: the WebP PMTiles archive holds every pyramid tile, pixel for pixel equal to
//! its PNG, and describes the same zooms and bounds. GDAL decodes both images independently of
//! the archive writer; CI hands `OVG_PMTILES_EVIDENCE` to the reference `pmtiles` reader
//! (`pmtiles_reference.py`).
use gdal::raster::{Buffer, RasterCreationOptions};
use gdal::spatial_ref::SpatialRef;
use gdal::{Dataset, DriverManager};
use ovg_pmtiles::{decode_directory, find, tile_id, Header, WEBP};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const WORKER: &str = env!("CARGO_BIN_EXE_ovg-raster-worker");

fn store(source: &Path, root: &Path, pmtiles: bool) -> Value {
    fs::create_dir(root).unwrap();
    let config = root.join("config.json");
    let cfg = json!({"third":"-","band_c":3,"params":null,"pmtiles":pmtiles});
    fs::write(&config, cfg.to_string()).unwrap();
    let reply = Command::new(WORKER)
        .arg("--store")
        .arg(source)
        .arg("-")
        .arg("rgb")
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

/// RGBA planes. libwebp drops an alpha channel that is opaque everywhere, so GDAL decodes such
/// a tile as RGB: its alpha is 255, which the caller still compares with the PNG's.
fn rgba(path: &Path) -> Vec<Vec<u8>> {
    let ds = Dataset::open(path).unwrap();
    let bands = ds.raster_count();
    assert!(
        bands == 3 || bands == 4,
        "{}: {bands} bands",
        path.display()
    );
    let mut planes: Vec<Vec<u8>> = (1..=bands)
        .map(|i| {
            ds.rasterband(i)
                .unwrap()
                .read_as::<u8>((0, 0), (256, 256), (256, 256), None)
                .unwrap()
                .data()
                .to_vec()
        })
        .collect();
    if bands == 3 {
        planes.push(vec![255; 256 * 256]);
    }
    planes
}

#[test]
fn webp_archive_matches_the_png_pyramid() {
    if DriverManager::get_driver_by_name("WEBP").is_err() {
        // The worker then reports `pmtiles: null`; CI images ship the WebP driver.
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("rgb.tif");
    let (w, h) = (600, 400);
    let mut ds = DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type_with_options::<u8, _>(
            &source,
            w,
            h,
            3,
            &RasterCreationOptions::from_iter(["TILED=YES"]),
        )
        .unwrap();
    ds.set_geo_transform(&[600000., 2., 0., 1200000., 0., -2.])
        .unwrap();
    ds.set_spatial_ref(&SpatialRef::from_epsg(32648).unwrap())
        .unwrap();
    for band in 1..=3 {
        let values = (0..w * h).map(|i| ((i % w) * band + i / w) as u8).collect();
        ds.rasterband(band)
            .unwrap()
            .write((0, 0), (w, h), &mut Buffer::new((w, h), values))
            .unwrap();
    }
    ds.close().unwrap();

    let plain = store(&source, &temp.path().join("plain"), false);
    assert!(plain.get("pmtiles").is_none(), "only requested archives");
    let root = temp.path().join("out");
    let value = store(&source, &root, true);
    let tiles = value["tiles"].as_array().unwrap();
    assert_eq!(value["tiles"], plain["tiles"]);
    assert_eq!(value["pmtiles"]["tiles"].as_u64(), Some(tiles.len() as u64));

    let archive = fs::read(root.join("tiles.pmtiles")).unwrap();
    assert_eq!(
        value["pmtiles"]["bytes"].as_u64(),
        Some(archive.len() as u64)
    );
    let header = Header::decode(&archive, archive.len() as u64).unwrap();
    assert_eq!(header.tile_type, WEBP);
    assert_eq!(Some(u64::from(header.max_zoom)), value["maxzoom"].as_u64());
    let bounds: Vec<f64> = serde_json::from_value(value["bounds"].clone()).unwrap();
    for (a, b) in header.bounds.iter().zip(&bounds) {
        assert!((a - b).abs() <= 1e-7, "{a} vs {b}");
    }
    let evidence = std::env::var_os("OVG_PMTILES_EVIDENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().join("evidence"));
    fs::create_dir_all(&evidence).unwrap();
    fs::write(evidence.join("tiles.pmtiles"), &archive).unwrap();
    let manifest = json!({"tiles":value["tiles"],"bounds":value["bounds"],
        "minzoom":value["pmtiles"]["minzoom"],"maxzoom":value["maxzoom"]});
    fs::write(evidence.join("manifest.json"), manifest.to_string()).unwrap();
    let section = |offset: u64, len: u64| &archive[offset as usize..(offset + len) as usize];
    let entries = decode_directory(section(header.root.0, header.root.1)).unwrap();
    assert_eq!(entries.len(), tiles.len());
    for tile in tiles {
        let [z, x, y] = [0, 1, 2].map(|i| tile[i].as_u64().unwrap());
        let e = find(&entries, tile_id(z as u8, x as u32, y as u32).unwrap()).unwrap();
        let webp = evidence.join(format!("{z}-{x}-{y}.webp"));
        fs::write(&webp, section(header.tiles.0 + e.offset, e.len)).unwrap();
        let (decoded, png) = (rgba(&webp), rgba(&root.join(format!("{z}-{x}-{y}.png"))));
        assert_eq!(decoded[3], png[3], "alpha of {z}/{x}/{y}");
        // Lossless WebP may drop colour under fully transparent pixels only.
        for band in 0..3 {
            for (i, alpha) in png[3].iter().enumerate() {
                if *alpha > 0 {
                    assert_eq!(decoded[band][i], png[band][i], "{z}/{x}/{y} band {band}");
                }
            }
        }
    }
}
