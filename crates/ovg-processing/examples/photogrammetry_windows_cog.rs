//! Real installed-GDAL qualification on deterministic synthetic raster fixtures.
//! Tiled RGBA exceeds the old 16-million-pixel assembled-raster limit.
use ovg_processing::photogrammetry::{
    disk_store::{Store, TileRef},
    flight, geotiff,
    local_worker::{ApprovedPack, Limits},
    ortho::Grid,
    tiles::Window,
    windows_cog::{self, Kind, Request, Source},
};
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: <runtime> <gdal_translate_sha> <gdalinfo_sha> <gdal_sha> <fresh-output>";
    let runtime = PathBuf::from(args.next().ok_or(usage)?);
    let mut sha = || args.next().and_then(|v| v.into_string().ok()).ok_or(usage);
    let translate = ApprovedPack {
        binary: runtime.join("bin/gdal_translate.exe"),
        sha256: sha()?,
    };
    let info = ApprovedPack {
        binary: runtime.join("bin/gdalinfo.exe"),
        sha256: sha()?,
    };
    let validator = ApprovedPack {
        binary: runtime.join("bin/gdal.exe"),
        sha256: sha()?,
    };
    let root = PathBuf::from(args.next().ok_or(usage)?);
    if args.next().is_some() || !root.is_absolute() || !runtime.is_absolute() {
        return Err(usage.into());
    }
    fs::create_dir(&root)?;
    let cancel = AtomicBool::new(false);
    let limits = Limits {
        timeout: Duration::from_secs(600),
        address_space_bytes: 2 << 30,
        max_file_bytes: 128 << 20,
        input_bytes: 128 << 20,
    };
    let g = Grid {
        origin_x: 500000.,
        origin_y: 1200000.,
        gsd: 0.05,
        width: 4096,
        height: 4096,
    };
    let epsg = 32648;
    let store = Store::open(&root.join("tiles")).map_err(|e| format!("{e:?}"))?;
    let mut refs = BTreeMap::new();
    let start = Instant::now();
    for y in (0..g.height).step_by(512) {
        for x in (0..g.width).step_by(512) {
            let w = Window {
                x,
                y,
                width: 512,
                height: 512,
            };
            let mut pixels = Vec::with_capacity(512 * 512 * 4);
            for yy in y..y + 512 {
                for xx in x..x + 512 {
                    let alpha = if (xx / 128 + yy / 128) % 13 == 0 {
                        0
                    } else {
                        255
                    };
                    pixels.extend([
                        ((xx / 4) % 256) as u8,
                        ((yy / 4) % 256) as u8,
                        (((xx / 16) ^ (yy / 16)) % 256) as u8,
                        alpha,
                    ]);
                }
            }
            let sub = Grid {
                origin_x: g.origin_x + f64::from(x) * g.gsd,
                origin_y: g.origin_y - f64::from(y) * g.gsd,
                width: 512,
                height: 512,
                ..g
            };
            let bytes = geotiff::rgba(sub, epsg, &pixels, 2 << 20).map_err(|e| format!("{e:?}"))?;
            let (sha256, bytes) = store.put(&bytes).map_err(|e| format!("{e:?}"))?;
            refs.insert(
                format!("tile-{y:05}-{x:05}"),
                TileRef {
                    window: w,
                    sha256,
                    bytes,
                },
            );
        }
    }
    let revision = store
        .publish(0, "fixture", epsg, refs)
        .map_err(|e| format!("{e:?}"))?;
    let digest = windows_cog::revision_sha256(&store, revision).map_err(|e| format!("{e:?}"))?;
    println!(
        "rgba_fixture=4096x4096 tiles=64 fixture_ms={}",
        start.elapsed().as_millis()
    );
    let convert = |source, grid, output: &std::path::Path| {
        windows_cog::convert(
            Request {
                source,
                grid,
                epsg,
                output,
                runtime: &runtime,
                translate: &translate,
                info: &info,
                validator: &validator,
                limits,
                max_total_bytes: 512 << 20,
                block: 512,
                threads: 2,
            },
            &cancel,
        )
        .map_err(|e| format!("{e:?}"))
    };
    let out = root.join("rgba");
    let rgba = convert(
        Source::Tiles {
            store: &store,
            revision,
            revision_sha256: &digest,
        },
        g,
        &out,
    )?;
    println!("rgba_receipt={}", serde_json::to_string(&rgba)?);
    assert_eq!(rgba.verified_pixels, 4096 * 4096);
    assert!(!rgba.overviews.is_empty());
    let elevation_grid = Grid {
        width: 1024,
        height: 768,
        ..g
    };
    let elevations: Vec<f32> = (0..elevation_grid.height)
        .flat_map(|y| {
            (0..elevation_grid.width).map(move |x| {
                if (x / 32 + y / 32) % 17 == 0 {
                    f32::NAN
                } else {
                    100. + x as f32 * 0.125 + y as f32 * 0.25
                }
            })
        })
        .collect();
    let tif = geotiff::elevation(elevation_grid, epsg, &elevations, 8 << 20)
        .map_err(|e| format!("{e:?}"))?;
    let path = root.join("elevation.tif");
    fs::write(&path, tif)?;
    let hash = flight::cloud_fingerprint(&path, 8 << 20, &cancel).map_err(|e| format!("{e:?}"))?;
    let elevation = convert(
        Source::Raster {
            path: &path,
            sha256: &hash,
            kind: Kind::Elevation,
            vertical_datum: Some("WGS84 ellipsoidal"),
        },
        elevation_grid,
        &root.join("elevation"),
    )?;
    println!("elevation_receipt={}", serde_json::to_string(&elevation)?);
    assert_eq!(elevation.verified_pixels, 1024 * 768);
    assert!(convert(
        Source::Raster {
            path: &path,
            sha256: &"0".repeat(64),
            kind: Kind::Elevation,
            vertical_datum: Some("WGS84 ellipsoidal")
        },
        elevation_grid,
        &root.join("rejected")
    )
    .is_err());
    assert!(!root.join("rejected").exists());
    println!("PASS real GDAL COG qualification");
    Ok(())
}
