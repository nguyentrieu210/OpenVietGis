//! Build an exact-grid GDAL VRT from verified immutable GeoTIFF shards.
//! VRT is not itself a COG; the host must qualify GDAL and independently inspect output.
use super::{disk_store, ortho::Grid, tiles::Window};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Overlap,
    Gap,
    Cancelled,
    Io(std::io::Error),
    Store(disk_store::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
fn validate_grid(g: Grid) -> bool {
    g.width > 0
        && g.height > 0
        && g.origin_x.is_finite()
        && g.origin_y.is_finite()
        && g.gsd.is_finite()
        && g.gsd > 0.
}
/// Sweep half-open Y events, maintaining disjoint X intervals. No raster-sized bitmap.
fn coverage(windows: &[Window], g: Grid) -> Result<(), Error> {
    if !validate_grid(g) || windows.is_empty() || windows.len() > 100_000 {
        return Err(Error::Invalid);
    }
    let mut events: BTreeMap<u32, Vec<(bool, u32, u32)>> = BTreeMap::new();
    for w in windows {
        let x = w.x.checked_add(w.width).ok_or(Error::Invalid)?;
        let y = w.y.checked_add(w.height).ok_or(Error::Invalid)?;
        if w.width == 0 || w.height == 0 || x > g.width || y > g.height {
            return Err(Error::Invalid);
        }
        events.entry(w.y).or_default().push((true, w.x, x));
        events.entry(y).or_default().push((false, w.x, x));
    }
    let mut active = BTreeSet::<(u32, u32)>::new();
    let mut span = 0u64;
    let mut prev = 0u32;
    for (y, mut changes) in events {
        if y > prev && span != u64::from(g.width) {
            return Err(Error::Gap);
        }
        changes.sort_unstable(); // removals before additions
        for (add, x, end) in changes {
            if add {
                if active
                    .range(..=(x, u32::MAX))
                    .next_back()
                    .is_some_and(|v| v.1 > x)
                    || active.range((x, 0)..).next().is_some_and(|v| v.0 < end)
                {
                    return Err(Error::Overlap);
                }
                if !active.insert((x, end)) {
                    return Err(Error::Overlap);
                }
                span += u64::from(end - x);
            } else {
                if !active.remove(&(x, end)) {
                    return Err(Error::Invalid);
                }
                span -= u64::from(end - x);
            }
        }
        prev = y;
    }
    if prev != g.height || !active.is_empty() {
        return Err(Error::Gap);
    }
    Ok(())
}
pub(super) fn header(p: &Path, w: Window, g: Grid, epsg: u16, len: u64) -> Result<(), Error> {
    let expect = u64::from(w.width)
        .checked_mul(u64::from(w.height))
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| n.checked_add(304))
        .ok_or(Error::Limit)?;
    if len != expect || len > 256 * 1024 * 1024 {
        return Err(Error::Invalid);
    }
    let mut h = [0u8; 304];
    File::open(p)?.read_exact(&mut h)?;
    // Generate the canonical header using a 1x1 tile, then patch dimensions and strip length.
    let sub = Grid {
        origin_x: g.origin_x + f64::from(w.x) * g.gsd,
        origin_y: g.origin_y - f64::from(w.y) * g.gsd,
        gsd: g.gsd,
        width: 1,
        height: 1,
    };
    let mut expected = super::geotiff::rgba(sub, epsg, &[0; 4], 308).map_err(|_| Error::Invalid)?;
    expected[18..22].copy_from_slice(&w.width.to_le_bytes());
    expected[30..34].copy_from_slice(&w.height.to_le_bytes());
    expected[102..106].copy_from_slice(&w.height.to_le_bytes());
    expected[114..118].copy_from_slice(&((len - 304) as u32).to_le_bytes());
    if h.as_slice() != &expected[..304] {
        return Err(Error::Invalid);
    }
    Ok(())
}
/// Fresh host-owned directory. No source path text is interpolated into XML.
pub fn stage_vrt(
    store: &disk_store::Store,
    revision: u64,
    g: Grid,
    root: &Path,
    max_xml: u64,
) -> Result<PathBuf, Error> {
    stage_vrt_inner(store, revision, g, root, max_xml, false, || false)
}

/// Windows provider staging must not share writable hardlinks with immutable
/// originals. Copy one bounded tile at a time, hash while copying, and never
/// assemble the full raster. All copied bytes are checked before VRT creation.
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
pub(super) fn stage_vrt_copy(
    store: &disk_store::Store,
    revision: u64,
    g: Grid,
    root: &Path,
    max_xml: u64,
    stop: impl FnMut() -> bool,
) -> Result<PathBuf, Error> {
    stage_vrt_inner(store, revision, g, root, max_xml, true, stop)
}
fn stage_vrt_inner(
    store: &disk_store::Store,
    revision: u64,
    g: Grid,
    root: &Path,
    max_xml: u64,
    copy: bool,
    mut stop: impl FnMut() -> bool,
) -> Result<PathBuf, Error> {
    if !root.is_absolute() || !validate_grid(g) || max_xml == 0 || max_xml > 256 * 1024 * 1024 {
        return Err(Error::Invalid);
    }
    let r = store.revision(revision).map_err(Error::Store)?;
    let windows: Vec<_> = r.tiles.values().map(|v| v.window).collect();
    coverage(&windows, g)?;
    fs::create_dir(root)?;
    fs::create_dir(root.join("tiles"))?;
    for (i, t) in r.tiles.values().enumerate() {
        if stop() {
            return Err(Error::Cancelled);
        }
        let p = store
            .verified_path(&t.sha256, t.bytes)
            .map_err(Error::Store)?;
        header(&p, t.window, g, r.epsg, t.bytes)?;
        if stop() {
            return Err(Error::Cancelled);
        }
        let target = root.join("tiles").join(format!("{i:06}.tif"));
        if copy {
            use sha2::{Digest, Sha256};
            let mut source = File::open(&p)?;
            let mut dest = File::options().write(true).create_new(true).open(&target)?;
            let mut sha = Sha256::new();
            let mut count = 0u64;
            let mut b = [0u8; 65536];
            loop {
                if stop() {
                    return Err(Error::Cancelled);
                }
                let n = source.read(&mut b)?;
                if n == 0 {
                    break;
                }
                count = count.checked_add(n as u64).ok_or(Error::Limit)?;
                if count > t.bytes {
                    return Err(Error::Invalid);
                }
                sha.update(&b[..n]);
                dest.write_all(&b[..n])?;
            }
            if count != t.bytes || format!("{:x}", sha.finalize()) != t.sha256 {
                return Err(Error::Invalid);
            }
            dest.sync_all()?;
            header(&target, t.window, g, r.epsg, t.bytes)?;
        } else {
            // Historical Linux lane: host mounts the immutable sources read-only.
            fs::hard_link(p, target)?;
        }
    }
    let vrt = root.join("mosaic.vrt");
    let mut f = File::options().write(true).create_new(true).open(&vrt)?;
    let mut count = 0u64;
    let mut append = |s: &str| -> Result<(), Error> {
        if stop() {
            return Err(Error::Cancelled);
        }
        count = count.checked_add(s.len() as u64).ok_or(Error::Limit)?;
        if count > max_xml {
            return Err(Error::Limit);
        }
        f.write_all(s.as_bytes())?;
        Ok(())
    };
    append(&format!("<VRTDataset rasterXSize=\"{}\" rasterYSize=\"{}\"><SRS>EPSG:{}</SRS><GeoTransform>{}, {}, 0, {}, 0, {}</GeoTransform>\n",g.width,g.height,r.epsg,g.origin_x,g.gsd,g.origin_y,-g.gsd))?;
    for (band, color) in [(1, "Red"), (2, "Green"), (3, "Blue"), (4, "Alpha")] {
        append(&format!(
            "<VRTRasterBand dataType=\"Byte\" band=\"{band}\"><ColorInterp>{color}</ColorInterp>\n"
        ))?;
        for (i, t) in r.tiles.values().enumerate() {
            let w = t.window;
            append(&format!("<SimpleSource><SourceFilename relativeToVRT=\"1\">tiles/{i:06}.tif</SourceFilename><SourceBand>{band}</SourceBand><SrcRect xOff=\"0\" yOff=\"0\" xSize=\"{}\" ySize=\"{}\"/><DstRect xOff=\"{}\" yOff=\"{}\" xSize=\"{}\" ySize=\"{}\"/></SimpleSource>\n",w.width,w.height,w.x,w.y,w.width,w.height))?;
        }
        append("</VRTRasterBand>\n")?;
    }
    append("</VRTDataset>\n")?;
    drop(append);
    f.sync_all()?;
    Ok(vrt)
}
/// Assemble a bounded single-strip RGBA GeoTIFF from an exact tiled revision.
/// Checks coverage, canonical GeoTIFF headers, and every content digest.
pub fn assemble_rgba(
    store: &disk_store::Store,
    revision: u64,
    g: Grid,
    epsg: u16,
    max_bytes: u64,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Vec<u8>, Error> {
    use std::io::{Seek, SeekFrom};
    if !validate_grid(g) {
        return Err(Error::Invalid);
    }
    let n = u64::from(g.width)
        .checked_mul(u64::from(g.height))
        .ok_or(Error::Limit)?;
    let size = n.checked_mul(4).ok_or(Error::Limit)?;
    if n > 16_000_000 || size.checked_add(304).is_none_or(|v| v > max_bytes) {
        return Err(Error::Limit);
    }
    let r = store.revision(revision).map_err(Error::Store)?;
    if r.epsg != epsg {
        return Err(Error::Invalid);
    }
    coverage(&r.tiles.values().map(|t| t.window).collect::<Vec<_>>(), g)?;
    let mut pixels = vec![0u8; size as usize];
    for tile in r.tiles.values() {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let p = store
            .verified_path(&tile.sha256, tile.bytes)
            .map_err(Error::Store)?;
        header(&p, tile.window, g, epsg, tile.bytes)?;
        let w = tile.window;
        let mut f = File::open(p)?;
        f.seek(SeekFrom::Start(304))?;
        let row = w.width as usize * 4;
        for y in w.y..w.y + w.height {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let at = (y as usize * g.width as usize + w.x as usize) * 4;
            f.read_exact(&mut pixels[at..at + row])?;
        }
        let mut extra = [0u8; 1];
        if f.read(&mut extra)? != 0 {
            return Err(Error::Invalid);
        }
        store
            .verify(&tile.sha256, tile.bytes)
            .map_err(Error::Store)?;
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    super::geotiff::rgba(g, epsg, &pixels, max_bytes).map_err(|_| Error::Limit)
}

/// Fixed local paths and options for an isolated GDAL 3.x worker; no shell strings.
pub fn cog_args(block: u16, threads: u8) -> Result<Vec<OsString>, Error> {
    if !matches!(block, 256 | 512 | 1024) || threads == 0 || threads > 32 {
        return Err(Error::Invalid);
    }
    Ok(vec![
        "-of".into(),
        "COG".into(),
        "-co".into(),
        "COMPRESS=DEFLATE".into(),
        "-co".into(),
        format!("BLOCKSIZE={block}").into(),
        "-co".into(),
        format!("NUM_THREADS={threads}").into(),
        "-co".into(),
        "BIGTIFF=IF_SAFER".into(),
        "-co".into(),
        "RESAMPLING=NEAREST".into(),
        "mosaic.vrt".into(),
        "mosaic.cog.tif".into(),
    ])
}
#[cfg(test)]
mod tests {
    use super::*;
    fn grid() -> Grid {
        Grid {
            origin_x: 500000.,
            origin_y: 1000000.,
            gsd: 1.,
            width: 2,
            height: 1,
        }
    }
    #[test]
    fn rejects_gaps_overlap() {
        let a = Window {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let b = Window { x: 1, ..a };
        assert!(coverage(&[a, b], grid()).is_ok());
        assert!(matches!(coverage(&[a], grid()), Err(Error::Gap)));
        assert!(matches!(coverage(&[a, a, b], grid()), Err(Error::Overlap)));
    }
    #[test]
    fn verified_shards_to_vrt() {
        let dir = std::env::temp_dir().join(format!("ovg-vrt-{}", uuid::Uuid::new_v4()));
        let store = disk_store::Store::open(&dir).unwrap();
        let g = grid();
        let mut tiles = BTreeMap::new();
        for x in 0..2 {
            let w = Window {
                x,
                y: 0,
                width: 1,
                height: 1,
            };
            let sub = Grid {
                origin_x: g.origin_x + f64::from(x),
                width: 1,
                ..g
            };
            let b = super::super::geotiff::rgba(sub, 32648, &[10, 20, 30, 255], 1024).unwrap();
            let (sha256, bytes) = store.put(&b).unwrap();
            tiles.insert(
                format!("t{x}"),
                disk_store::TileRef {
                    window: w,
                    sha256,
                    bytes,
                },
            );
        }
        store.publish(0, "grid", 32648, tiles).unwrap();
        let vrt = stage_vrt(&store, 1, g, &dir.join("export"), 100000).unwrap();
        let s = fs::read_to_string(vrt).unwrap();
        assert_eq!(s.matches("<SimpleSource>").count(), 8);
        assert!(s.contains("EPSG:32648"));
        assert!(cog_args(512, 4).is_ok());
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn assembled_pixels_are_ordered_and_tampering_fails() {
        let dir = std::env::temp_dir().join(format!("ovg-assemble-{}", uuid::Uuid::new_v4()));
        let store = disk_store::Store::open(&dir).unwrap();
        let g = grid();
        let mut refs = BTreeMap::new();
        for x in 0..2 {
            let color = [10 + x as u8, 20, 30, if x == 0 { 255 } else { 0 }];
            let sub = Grid {
                origin_x: g.origin_x + f64::from(x),
                width: 1,
                ..g
            };
            let bytes = super::super::geotiff::rgba(sub, 32648, &color, 1024).unwrap();
            let (sha256, bytes) = store.put(&bytes).unwrap();
            refs.insert(
                format!("tile-{}", 1 - x),
                disk_store::TileRef {
                    window: Window {
                        x,
                        y: 0,
                        width: 1,
                        height: 1,
                    },
                    sha256,
                    bytes,
                },
            );
        }
        store.publish(0, "grid", 32648, refs.clone()).unwrap();
        let data = assemble_rgba(&store, 1, g, 32648, 1024, || false).unwrap();
        assert_eq!(&data[304..], &[10, 20, 30, 255, 11, 20, 30, 0]);
        assert!(matches!(
            assemble_rgba(&store, 1, g, 32648, 311, || false),
            Err(Error::Limit)
        ));
        assert!(matches!(
            assemble_rgba(&store, 1, g, 32648, 1024, || true),
            Err(Error::Cancelled)
        ));
        assert!(assemble_rgba(&store, 1, g, 32649, 1024, || false).is_err());
        let tile = refs.values().next().unwrap();
        let p = store.verified_path(&tile.sha256, tile.bytes).unwrap();
        let mut b = fs::read(&p).unwrap();
        b[304] ^= 1;
        fs::write(p, b).unwrap();
        assert!(assemble_rgba(&store, 1, g, 32648, 1024, || false).is_err());
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn provider_vrt_uses_private_copies_and_rejects_cancelled_stage() {
        let root = std::env::temp_dir().join(format!("ovg-copy-vrt-{}", uuid::Uuid::new_v4()));
        let store = disk_store::Store::open(&root).unwrap();
        let grid = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: 1,
            height: 1,
        };
        let b = super::super::geotiff::rgba(grid, 32648, &[7, 8, 9, 255], 1024).unwrap();
        let (sha256, bytes) = store.put(&b).unwrap();
        store
            .publish(
                0,
                "fixture",
                32648,
                [(
                    "tile".into(),
                    disk_store::TileRef {
                        window: Window {
                            x: 0,
                            y: 0,
                            width: 1,
                            height: 1,
                        },
                        sha256: sha256.clone(),
                        bytes,
                    },
                )]
                .into_iter()
                .collect(),
            )
            .unwrap();
        let stage = root.join("private-stage");
        stage_vrt_copy(&store, 1, grid, &stage, 4096, || false).unwrap();
        let path = stage.join("tiles/000000.tif");
        assert_eq!(fs::read(&path).unwrap(), b);
        // A write by the external provider cannot change the original store object.
        let mut changed = b.clone();
        changed[304] ^= 1;
        fs::write(path, changed).unwrap();
        store.verify(&sha256, bytes).unwrap();
        assert!(matches!(
            stage_vrt_copy(&store, 1, grid, &root.join("cancelled"), 4096, || true),
            Err(Error::Cancelled)
        ));
        assert!(!root.join("cancelled/mosaic.vrt").exists());
        let _ = fs::remove_dir_all(root);
    }
}
