//! SPEC 094 FR-006..FR-008: PMF ground classification of a LAS/LAZ source in two
//! streaming passes: ground grid (DTM GeoTIFF), then per-point classes into LAS 1.2.
//! Ported from the removed Desktop host (`unified_assets.rs::ground_run` at 0c49d376).
//! [`run`] writes to writers the caller supplies, so any host can reuse it;
//! [`run_to_files`] stages files next to each destination and places them all or none.
use super::{geotiff, las_export as le, pmf, point_ground as pg};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub type R<T> = Result<T, &'static str>;
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct GroundRequest {
    pub gsd: f64,
    pub tolerance: f64,
    pub object: f64,
    pub dtm: bool,
    pub las: bool,
}
#[derive(Debug, serde::Serialize)]
pub struct GroundReceipt {
    pub points: u64,
    pub ground: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub accepted: u64,
    pub rejected: u64,
    pub unsupported: u64,
}
pub const MAX_GROUND_POINTS: u64 = 50_000_000;

/// `open` yields an independent reader per pass. Nothing is written to `dtm` or
/// `out` unless pass 1 succeeds; on any error the caller discards both writers.
pub fn run<W: Write + Seek>(
    mut open: impl FnMut() -> R<las::Reader>,
    epsg: u32,
    q: &GroundRequest,
    dtm: Option<&mut dyn Write>,
    out: Option<&mut W>,
    cancel: &AtomicBool,
) -> R<GroundReceipt> {
    if !pg::metric_crs(epsg) {
        return Err("GROUND_CRS_METRIC_REQUIRED");
    }
    if !(0.1..=100.).contains(&q.gsd)
        || !(0.01..=10.).contains(&q.tolerance)
        || !(q.gsd..=2000.).contains(&q.object)
        || (dtm.is_none() && out.is_none())
    {
        return Err("INVALID_GROUND_REQUEST");
    }
    let stop = || cancel.load(Ordering::Acquire);
    let mut r = open()?;
    let (count, b, t, deep) = {
        let h = r.header();
        (
            h.number_of_points(),
            h.bounds(),
            *h.transforms(),
            (8..=15).any(|n| h.number_of_points_by_return(n).is_some_and(|c| c > 0)),
        )
    };
    if count == 0 || count > MAX_GROUND_POINTS {
        return Err("RESOURCE_LIMIT");
    }
    // LAS 1.2 format 2 holds returns 1-7 and classes 0-31: refuse from the header, else at the first such point in pass 1.
    let las12 = |p: &las::Point| {
        p.return_number <= 7
            && p.number_of_returns <= 7
            && (p.is_overlap || u8::from(p.classification) <= 31)
    };
    if out.is_some() && deep {
        return Err("LAS12_ATTRIBUTE_RANGE");
    }
    let mut failed = None;
    let points = std::iter::from_fn(|| loop {
        match r.read_point() {
            Ok(Some(p)) if out.is_some() && !las12(&p) => {
                failed = Some("LAS12_ATTRIBUTE_RANGE");
                return None;
            }
            Ok(Some(p)) if pg::noise(u8::from(p.classification)) => continue,
            Ok(Some(p)) => return Some([p.x, p.y, p.z]),
            Ok(None) => return None,
            Err(_) => {
                failed = Some("INVALID_POINT_CLOUD");
                return None;
            }
        }
    });
    // PDAL-style PMF defaults; the window covers the largest object to remove.
    let policy = pg::Policy {
        gsd: q.gsd,
        tolerance_m: q.tolerance,
        max_cells: 4_000_000,
        max_points: count,
        pmf: pmf::Policy {
            max_radius: (q.object / q.gsd / 2.).ceil().clamp(1., 256.) as u16,
            initial_threshold_m: 0.15,
            slope: 1.,
            max_threshold_m: 2.5,
            max_work_bytes: 256 << 20,
            max_cell_passes: 1 << 31,
        },
    };
    let g = pg::analyse(points, [b.min.x, b.min.y], [b.max.x, b.max.y], policy, stop);
    // A read failure ends pass 1 early; report it, not what analyse made of the partial cloud.
    if let Some(e) = failed {
        return Err(e);
    }
    let g = g.map_err(|e| match e {
        pg::Error::Cancelled => "CANCELLED",
        pg::Error::Limit => "GROUND_GRID_LIMIT",
        pg::Error::NoGround => "NO_GROUND_FOUND",
        pg::Error::Invalid => "INVALID_POINT_CLOUD",
    })?;
    drop(r);
    if let Some(w) = dtm {
        let tif = geotiff::elevation(g.grid, epsg as u16, &g.dtm, 256 << 20)
            .map_err(|_| "DTM_EXPORT_FAILED")?;
        w.write_all(&tif)
            .and_then(|_| w.flush())
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
    }
    let mut ground = None;
    if let Some(out) = out {
        let mut r = open()?;
        let mut n = 0u64;
        // The source's own per-axis transforms: every source point quantizes back into i32.
        let mut w = le::SurveyWriter::new(
            out,
            epsg as u16,
            [t.x.scale, t.y.scale, t.z.scale],
            [t.x.offset, t.y.offset, t.z.offset],
        )
        .map_err(|_| "LAS_EXPORT_FAILED")?;
        for (i, p) in r.points().enumerate() {
            if i % 65536 == 0 && stop() {
                return Err("CANCELLED");
            }
            let p = p.map_err(|_| "INVALID_POINT_CLOUD")?;
            // LAS 1.2 has no overlap bit: overlap points keep ASPRS class 12 (the reader turns 12 into 1 + flag).
            let class = if p.is_overlap {
                12
            } else {
                g.classify([p.x, p.y, p.z], u8::from(p.classification))
            };
            if class == pg::GROUND {
                n += 1;
            }
            w.push(le::SurveyPoint {
                xyz: [p.x, p.y, p.z],
                intensity: p.intensity,
                return_number: p.return_number,
                returns: p.number_of_returns,
                class,
                synthetic: p.is_synthetic,
                key_point: p.is_key_point,
                withheld: p.is_withheld,
                rgb: p.color.map(|c| [c.red, c.green, c.blue]),
            })
            .map_err(|e| {
                if matches!(e, le::StreamError::Invalid) {
                    "LAS12_ATTRIBUTE_RANGE"
                } else {
                    "LAS_EXPORT_FAILED"
                }
            })?;
        }
        if w.finish().map_err(|_| "LAS_EXPORT_FAILED")?.points != count {
            return Err("TRUNCATED_POINT_CLOUD");
        }
        ground = Some(n);
    }
    if stop() {
        return Err("CANCELLED");
    }
    Ok(GroundReceipt {
        points: count,
        ground,
        width: g.grid.width,
        height: g.grid.height,
        accepted: g.accepted,
        rejected: g.rejected,
        unsupported: g.unsupported,
    })
}

/// A private file created next to its destination; removed on drop unless placed.
pub struct Staged {
    file: std::fs::File,
    tmp: PathBuf,
    path: PathBuf,
}
impl Staged {
    pub fn new(path: &Path) -> R<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = path.file_name().ok_or("INVALID_STORAGE")?.to_string_lossy();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{name}.{}-{n}.part", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        Ok(Self {
            file,
            tmp,
            path: path.to_path_buf(),
        })
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.tmp);
    }
}
/// Renames every staged file onto its destination (replacing it): all or none.
/// A failed rename removes the outputs this call already placed.
pub fn place(staged: &[Staged]) -> R<()> {
    for s in staged {
        s.file.sync_all().map_err(|_| "STORAGE_UNAVAILABLE")?;
    }
    for (i, s) in staged.iter().enumerate() {
        if std::fs::rename(&s.tmp, &s.path).is_err() {
            for p in &staged[..i] {
                let _ = std::fs::remove_file(&p.path);
            }
            return Err("DESTINATION_UNAVAILABLE");
        }
    }
    Ok(())
}
/// [`run`] into the DTM and LAS paths a host's save dialog confirmed.
pub fn run_to_files(
    open: impl FnMut() -> R<las::Reader>,
    epsg: u32,
    q: &GroundRequest,
    dtm: Option<&Path>,
    out: Option<&Path>,
    cancel: &AtomicBool,
) -> R<GroundReceipt> {
    let mut d = dtm.map(Staged::new).transpose()?;
    let mut o = out.map(Staged::new).transpose()?;
    let r = run(
        open,
        epsg,
        q,
        d.as_mut().map(|s| &mut s.file as &mut dyn Write),
        o.as_mut().map(|s| &mut s.file),
        cancel,
    )?;
    place(&d.into_iter().chain(o).collect::<Vec<_>>())?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reader(path: &Path) -> impl FnMut() -> R<las::Reader> + '_ {
        move || las::Reader::from_path(path).map_err(|_| "INVALID_LAS")
    }
    fn no_part_files(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part"))
    }
    #[test]
    fn las_ground_dtm_and_classified_export() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("cloud.las");
        let mut w = las::Writer::from_path(&src, las::Header::default()).unwrap();
        // 20 x 20 m ground at 10 m, 0.5 m spacing, a 4 x 4 m roof at 18 m and one low-noise point.
        for i in 0..40 {
            for j in 0..40 {
                let (x, y) = (f64::from(i) * 0.5 + 0.25, f64::from(j) * 0.5 + 0.25);
                let roof = (8. ..12.).contains(&x) && (8. ..12.).contains(&y);
                w.write_point(las::Point {
                    x: 500000. + x,
                    y: 1200000. + y,
                    z: if roof { 18. } else { 10. },
                    intensity: 7,
                    return_number: 1,
                    number_of_returns: 1,
                    ..Default::default()
                })
                .unwrap();
            }
        }
        w.write_point(las::Point {
            x: 500005.25,
            y: 1200005.25,
            z: -40.,
            classification: las::point::Classification::new(7).unwrap(),
            ..Default::default()
        })
        .unwrap();
        w.close().unwrap();
        drop(w);
        let q = GroundRequest {
            gsd: 1.,
            tolerance: 0.3,
            object: 10.,
            dtm: true,
            las: true,
        };
        let (tif, out) = (d.path().join("dtm.tif"), d.path().join("classified.las"));
        let no = AtomicBool::new(false);
        let r = run_to_files(reader(&src), 32648, &q, Some(&tif), Some(&out), &no).unwrap();
        assert_eq!(
            (
                r.points,
                r.ground,
                r.width,
                r.height,
                r.rejected,
                r.unsupported
            ),
            (1601, Some(1536), 20, 20, 16, 0)
        );
        let mut back = las::Reader::from_path(&out).unwrap();
        assert_eq!(back.header().number_of_points(), 1601);
        let mut classes = [0u32; 32];
        for p in back.points() {
            let p = p.unwrap();
            classes[usize::from(u8::from(p.classification))] += 1;
            if p.z > 0. {
                assert_eq!(
                    (p.intensity, p.return_number, p.number_of_returns),
                    (7, 1, 1)
                )
            }
        }
        assert_eq!((classes[2], classes[1], classes[7]), (1536, 64, 1));
        // Float32 DTM strip at byte 296: the 16 roof cells are NaN, the ground cells 10 m.
        let bytes = std::fs::read(&tif).unwrap();
        assert_eq!(&bytes[..4], b"II*\0");
        let z: Vec<f32> = bytes[296..]
            .chunks(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(z.len(), 400);
        assert_eq!(z.iter().filter(|v| v.is_nan()).count(), 16);
        assert!(z
            .iter()
            .filter(|v| !v.is_nan())
            .all(|&v| (v - 10.).abs() < 1e-3));
        // The same core into in-memory writers: a non-native host gets identical bytes.
        let (mut tif_mem, mut las_mem) = (Vec::new(), std::io::Cursor::new(Vec::new()));
        run(
            reader(&src),
            32648,
            &q,
            Some(&mut tif_mem),
            Some(&mut las_mem),
            &no,
        )
        .unwrap();
        assert_eq!(tif_mem, bytes);
        assert_eq!(las_mem.into_inner(), std::fs::read(&out).unwrap());
        // A destination the save dialog confirmed is replaced; a failed later rename removes the earlier output.
        std::fs::write(&tif, b"old").unwrap();
        run_to_files(reader(&src), 32648, &q, Some(&tif), None, &no).unwrap();
        assert_eq!(&std::fs::read(&tif).unwrap()[..4], b"II*\0");
        let (pair, dir) = (d.path().join("pair.tif"), d.path().join("dir.las"));
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(
            run_to_files(reader(&src), 32648, &q, Some(&pair), Some(&dir), &no).unwrap_err(),
            "DESTINATION_UNAVAILABLE"
        );
        assert!(!pair.exists() && dir.is_dir());
        assert_eq!(
            run_to_files(
                reader(&src),
                4326,
                &q,
                Some(&d.path().join("x.tif")),
                None,
                &no
            )
            .unwrap_err(),
            "GROUND_CRS_METRIC_REQUIRED"
        );
        let bad = GroundRequest { gsd: 0.05, ..q };
        assert_eq!(
            run_to_files(
                reader(&src),
                32648,
                &bad,
                Some(&d.path().join("g.tif")),
                None,
                &no
            )
            .unwrap_err(),
            "INVALID_GROUND_REQUEST"
        );
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            run_to_files(
                reader(&src),
                32648,
                &q,
                Some(&d.path().join("y.tif")),
                None,
                &cancelled
            )
            .unwrap_err(),
            "CANCELLED"
        );
        assert!(!d.path().join("x.tif").exists() && !d.path().join("y.tif").exists());
        assert!(no_part_files(d.path()));
    }
    // 10 x 10 m flat cloud at UTM 48N northings, 1 cm XY and 1 mm Z scales, zero offsets.
    fn utm_cloud(path: &Path, version: (u8, u8), format: u8, point: impl Fn(u8, u8) -> las::Point) {
        let mut b = las::Builder::from(version);
        b.point_format = las::point::Format::new(format).unwrap();
        let (xy, z) = (
            las::Transform {
                scale: 0.01,
                offset: 0.,
            },
            las::Transform {
                scale: 0.001,
                offset: 0.,
            },
        );
        b.transforms = las::Vector { x: xy, y: xy, z };
        let mut w = las::Writer::from_path(path, b.into_header().unwrap()).unwrap();
        for i in 0..10 {
            for j in 0..10 {
                w.write_point(las::Point {
                    x: 600000. + f64::from(i),
                    y: 2300000. + f64::from(j),
                    z: 5.,
                    ..point(i, j)
                })
                .unwrap()
            }
        }
        w.close().unwrap();
    }
    #[test]
    fn utm_scales_flags_and_las12_range() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("utm.las");
        let no = AtomicBool::new(false);
        let q = GroundRequest {
            gsd: 1.,
            tolerance: 0.3,
            object: 4.,
            dtm: false,
            las: true,
        };
        // One shared 1 mm scale would put 2 300 009 m at 2.3e9 > i32::MAX.
        utm_cloud(&src, (1, 2), 0, |i, j| las::Point {
            return_number: 1,
            number_of_returns: 1,
            is_withheld: i + j == 0,
            is_synthetic: i + j == 0,
            is_overlap: (i, j) == (1, 0),
            ..Default::default()
        });
        let out = d.path().join("utm-classified.las");
        let r = run_to_files(reader(&src), 32648, &q, None, Some(&out), &no).unwrap();
        assert_eq!((r.points, r.ground), (100, Some(99)));
        let mut back = las::Reader::from_path(&out).unwrap();
        let t = *back.header().transforms();
        assert_eq!((t.x.scale, t.y.scale, t.z.scale), (0.01, 0.01, 0.001));
        let p: Vec<las::Point> = back.points().map(Result::unwrap).collect();
        assert!((p[99].y - 2300009.).abs() < 1e-6 && (p[99].z - 5.).abs() < 1e-6);
        assert!(
            p[0].is_withheld
                && p[0].is_synthetic
                && !p[0].is_overlap
                && u8::from(p[0].classification) == 2
        );
        assert!(p[10].is_overlap && !p[10].is_withheld && !p[11].is_overlap);
        // LAS 1.4 format 6: returns above 7 are refused from the header, classes above 31 at the first point of pass 1.
        let deep = d.path().join("deep.las");
        utm_cloud(&deep, (1, 4), 6, |_, _| las::Point {
            return_number: 9,
            number_of_returns: 9,
            gps_time: Some(0.),
            ..Default::default()
        });
        let a = d.path().join("a.las");
        assert_eq!(
            run_to_files(reader(&deep), 32648, &q, None, Some(&a), &no).unwrap_err(),
            "LAS12_ATTRIBUTE_RANGE"
        );
        let user = d.path().join("user.las");
        utm_cloud(&user, (1, 4), 6, |_, _| las::Point {
            return_number: 1,
            number_of_returns: 1,
            classification: las::point::Classification::new(40).unwrap(),
            gps_time: Some(0.),
            ..Default::default()
        });
        let b = d.path().join("b.las");
        assert_eq!(
            run_to_files(reader(&user), 32648, &q, None, Some(&b), &no).unwrap_err(),
            "LAS12_ATTRIBUTE_RANGE"
        );
        // The refusal comes before any output: no destination and no staged file is left.
        let mut mem = std::io::Cursor::new(Vec::new());
        assert_eq!(
            run(reader(&user), 32648, &q, None, Some(&mut mem), &no).unwrap_err(),
            "LAS12_ATTRIBUTE_RANGE"
        );
        assert!(mem.into_inner().is_empty());
        assert!(!a.exists() && !b.exists() && no_part_files(d.path()));
        let dtm = GroundRequest {
            dtm: true,
            las: false,
            ..q
        };
        let user_tif = d.path().join("user.tif");
        assert!(run_to_files(reader(&user), 32648, &dtm, Some(&user_tif), None, &no).is_ok());
    }
    #[test]
    fn read_error_wins_over_partial_analysis() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("cut.las");
        utm_cloud(&src, (1, 2), 0, |_, _| las::Point {
            return_number: 1,
            number_of_returns: 1,
            ..Default::default()
        });
        // Cut inside the first record: no point reads, so a partial-data analysis would say NO_GROUND_FOUND.
        let b = std::fs::read(&src).unwrap();
        let start = u32::from_le_bytes(b[96..100].try_into().unwrap()) as usize;
        std::fs::write(&src, &b[..start + 10]).unwrap();
        let q = GroundRequest {
            gsd: 1.,
            tolerance: 0.3,
            object: 10.,
            dtm: true,
            las: false,
        };
        let cut = d.path().join("cut.tif");
        assert_eq!(
            run_to_files(
                reader(&src),
                32648,
                &q,
                Some(&cut),
                None,
                &AtomicBool::new(false)
            )
            .unwrap_err(),
            "INVALID_POINT_CLOUD"
        );
        assert!(!cut.exists() && no_part_files(d.path()));
    }
}
