//! Survey deliverables (spec 097): DSM/DTM COGs, contours, orthomosaic COG and
//! LAS/LAZ/PLY built inside the project from a dense product, exported as a
//! copy, and contours added to the project as a vector layer.
use super::{
    acquire, active, alignment_path, product, qualify_gcp, read_json, sparse_receipt, write_new,
    AlignmentReceipt, GcpFile, JobKind, SparseProgress, ALIGNMENT_RECEIPT_LIMIT,
};
use crate::{
    host::{Host, LayerInfo},
    Reply,
};
use ovg_processing::photogrammetry::{ortho::Grid, products};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

const RUNS: &str = "photogrammetry-products";
const MAX_RUNS: usize = 8;
/// Phase reported while LAS is compressed to LAZ, after the `products::Stage` phases.
const LAZ_PHASE: u64 = 7;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductRun {
    pub job_id: Uuid,
    pub product_id: Uuid,
    pub manifest: products::Manifest,
}

fn code(e: products::Error) -> &'static str {
    use products::Error as E;
    match e {
        E::Invalid => "INVALID_PRODUCT_OPTIONS",
        E::Limit => "RESOURCE_LIMIT",
        E::Cancelled => "CANCELLED",
        E::Coverage => "PHOTO_DSM_COVERAGE",
        E::Cloud => "INVALID_CLOUD",
        E::Model => "PHOTO_MODEL_REOPEN_FAILED",
        E::Stage(s) => s,
        E::Io(_) => "STORAGE_UNAVAILABLE",
    }
}
fn fail<E>(_: E) -> &'static str {
    "LAZ_FAILED"
}

/// Stages report progress only between long passes: poll the workspace so
/// closing the project also stops the build.
fn watch<T>(h: &Host, handle: Uuid, cancel: &AtomicBool, f: impl FnOnce() -> T) -> T {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    std::thread::scope(|scope| {
        let (done, wait) = channel::<()>();
        scope.spawn(move || {
            while wait.recv_timeout(std::time::Duration::from_millis(500))
                == Err(RecvTimeoutError::Timeout)
            {
                if h.generation(handle).is_err() {
                    cancel.store(true, Ordering::Release);
                }
            }
        });
        let out = f();
        drop(done);
        out
    })
}

fn sha256(path: &Path) -> Result<(u64, String), &'static str> {
    let mut h = Sha256::new();
    let n = std::io::copy(
        &mut File::open(path).map_err(|_| "STORAGE_UNAVAILABLE")?,
        &mut h,
    )
    .map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok((n, format!("{:x}", h.finalize())))
}

/// LAS 1.4 to LAZ with laz-rs (Apache-2.0). The copy is reopened: count,
/// compression, format 7 and the WKT CRS are checked, and a prefix is compared
/// point by point with the source.
fn compress(src: &Path, dst: &Path, cancel: &AtomicBool) -> Result<(u64, String), &'static str> {
    let mut r = las::Reader::from_path(src).map_err(fail)?;
    let n = r.header().number_of_points();
    let mut w = las::Writer::from_path(dst, r.header().clone()).map_err(fail)?;
    for (i, p) in r.points().enumerate() {
        if i % (1 << 20) == 0 && cancel.load(Ordering::Acquire) {
            return Err("CANCELLED");
        }
        w.write_point(p.map_err(fail)?).map_err(fail)?;
    }
    w.into_inner()
        .map_err(fail)?
        .into_inner()
        .map_err(fail)?
        .sync_all()
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    let mut a = las::Reader::from_path(src).map_err(fail)?;
    let mut b = las::Reader::from_path(dst).map_err(fail)?;
    let h = b.header();
    if h.number_of_points() != n
        || !h.point_format().is_compressed
        || h.point_format().to_u8().ok() != Some(7)
        || !h.has_wkt_crs()
        || !h
            .vlrs()
            .iter()
            .any(|v| v.user_id == "LASF_Projection" && v.record_id == 2112)
    {
        return Err("LAZ_VERIFY");
    }
    for _ in 0..n.min(100_000) {
        if a.read_point().map_err(fail)? != b.read_point().map_err(fail)? {
            return Err("LAZ_VERIFY");
        }
    }
    sha256(dst)
}

fn read_run(project: &Path, id: Uuid) -> Result<(PathBuf, ProductRun), &'static str> {
    let base = project.join(RUNS);
    let root = base.join(id.to_string());
    for p in [&base, &root] {
        if !fs::symlink_metadata(p)
            .map_err(|_| "INVALID_PHOTO_ROOT")?
            .file_type()
            .is_dir()
        {
            return Err("INVALID_PHOTO_ROOT");
        }
    }
    let run: ProductRun = read_json(&root.join("run.json"), 1 << 20)?;
    if run.job_id != id {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok((root, run))
}

#[tauri::command]
pub fn desktop_photo_products_status(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
) -> Reply<Option<SparseProgress>> {
    crate::trusted(&window)?;
    host.generation(handle).map_err(str::to_owned)?;
    let s = active().lock().map_err(|_| "SESSION_FAILED".to_owned())?;
    Ok(s.as_ref()
        .filter(|v| v.handle == handle && v.id == id && v.kind == JobKind::Product)
        .map(|v| SparseProgress {
            phase: v.phase.load(Ordering::Acquire),
            completed: v.completed.load(Ordering::Acquire),
            total: v.total_files.load(Ordering::Acquire),
        }))
}

/// Build the deliverables of one dense product into `photogrammetry-products/<id>`.
/// The GCP alignment is requalified first; nothing is kept unless every file
/// was read back.
#[tauri::command]
pub async fn desktop_photo_build_products(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    product_id: Uuid,
    options: products::Options,
    laz: bool,
) -> Reply<ProductRun> {
    crate::run(window, host.inner().clone(), move |h| {
        if !(options.dsm_gsd.is_finite() && options.dsm_gsd > 0.) || (laz && !options.las) {
            return Err("INVALID_PRODUCT_OPTIONS");
        }
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id, JobKind::Product)?;
        let job = &guard.0;
        let (root, p) = product(&project, product_id)?;
        let aroot = alignment_path(&project, p.alignment_id)?;
        let a: AlignmentReceipt = read_json(&aroot.join("receipt.json"), ALIGNMENT_RECEIPT_LIMIT)?;
        let q: GcpFile = read_json(&aroot.join("gcp.json"), 2 << 20)?;
        if a.job_id != p.alignment_id
            || a.model_sha256 != p.model_sha256
            || q.epsg != p.epsg
            || q.vertical_datum != p.vertical_datum
        {
            return Err("PHOTO_MODEL_MISMATCH");
        }
        let sparse = sparse_receipt(&project, a.sparse_id)?;
        let model_root = project
            .join("photogrammetry-reconstruction")
            .join(a.sparse_id.to_string());
        let aligned = qualify_gcp(&model_root, &sparse, &q, &job.cancel)?;
        let base = project.join(RUNS);
        fs::create_dir_all(&base).map_err(|_| "STORAGE_UNAVAILABLE")?;
        if !fs::symlink_metadata(&base)
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .file_type()
            .is_dir()
        {
            return Err("INVALID_PHOTO_ROOT");
        }
        if fs::read_dir(&base)
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .take(MAX_RUNS)
            .count()
            >= MAX_RUNS
        {
            return Err("PHOTO_RECONSTRUCTION_LIMIT");
        }
        let dest = base.join(id.to_string());
        if dest.exists() {
            return Err("PHOTO_JOB_EXISTS");
        }
        let stage = tempfile::Builder::new()
            .prefix(".products-")
            .tempdir_in(&base)
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        let (out, scratch) = (stage.path().join("run"), stage.path().join("scratch"));
        for d in [&out, &scratch] {
            fs::create_dir(d).map_err(|_| "STORAGE_UNAVAILABLE")?;
        }
        let g = &p.grid;
        let request = products::Request {
            aligned: &aligned,
            model_root: &model_root,
            registered: sparse.registered,
            cloud: &root.join("worker/dense/fused.ply"),
            cloud_sha256: &p.cloud_sha256,
            cloud_bytes: p.cloud_bytes,
            points: p.points,
            extent: Grid {
                origin_x: g.origin_x,
                origin_y: g.origin_y,
                gsd: g.gsd,
                width: g.width,
                height: g.height,
            },
            options,
            out: &out,
            scratch: &scratch,
            // shortcut: fixed budgets, free RAM/disk are not probed off Linux; an I/O error aborts and the staging is removed.
            memory_bytes: 1 << 30,
            disk_bytes: 256 << 30,
        };
        let stopped = || job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
        let mut manifest = watch(&h, handle, &job.cancel, || {
            products::build(&request, &job.cancel, |s, n, t| {
                job.phase.store(s as u64 + 1, Ordering::Release);
                job.completed.store(n, Ordering::Release);
                job.total_files.store(t, Ordering::Release);
            })
        })
        .map_err(|e| {
            if stopped() {
                "CANCELLED"
            } else {
                eprintln!("photo products failed: {e:?}");
                code(e)
            }
        })?;
        let _ = fs::remove_dir_all(&scratch);
        if laz {
            job.phase.store(LAZ_PHASE, Ordering::Release);
            let cloud = manifest
                .products
                .iter()
                .find(|x| x.kind == "las")
                .cloned()
                .ok_or("LAZ_FAILED")?;
            let (bytes, sha256) = watch(&h, handle, &job.cancel, || {
                compress(
                    &out.join(&cloud.file),
                    &out.join("DenseCloud.laz"),
                    &job.cancel,
                )
            })?;
            manifest.products.push(products::Product {
                kind: "laz".into(),
                file: "DenseCloud.laz".into(),
                bytes,
                sha256,
                ..cloud
            });
            fs::remove_file(out.join("products.json")).map_err(|_| "STORAGE_UNAVAILABLE")?;
            write_new(
                &out.join("products.json"),
                &serde_json::to_vec_pretty(&manifest).map_err(|_| "INVALID_PHOTO_RECEIPT")?,
            )?;
        }
        let run = ProductRun {
            job_id: id,
            product_id,
            manifest,
        };
        write_new(
            &out.join("run.json"),
            &serde_json::to_vec(&run).map_err(|_| "INVALID_PHOTO_RECEIPT")?,
        )?;
        if stopped() {
            return Err("CANCELLED");
        }
        if dest.exists() {
            return Err("PHOTO_JOB_EXISTS");
        }
        fs::rename(&out, &dest).map_err(|_| "STORAGE_UNAVAILABLE")?;
        Ok(run)
    })
    .await
}

#[tauri::command]
pub async fn desktop_photo_product_runs(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
) -> Reply<Vec<ProductRun>> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let base = project.join(RUNS);
        match fs::symlink_metadata(&base) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Ok(m) if m.file_type().is_dir() => {}
            _ => return Err("INVALID_PHOTO_ROOT"),
        }
        let mut out = Vec::new();
        for e in fs::read_dir(base)
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .take(MAX_RUNS + 4)
        {
            let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
            // Staging directories are not UUID-named; a damaged run is not listed.
            let Some(id) = e.file_name().to_str().and_then(|n| Uuid::parse_str(n).ok()) else {
                continue;
            };
            if let Ok((_, run)) = read_run(&project, id) {
                out.push(run);
            }
        }
        out.sort_by_key(|r| r.job_id);
        Ok(out)
    })
    .await
}

/// Native folder picker, fresh `OpenVietGIS-products-<run>` directory, no overwrite.
#[tauri::command]
pub async fn desktop_photo_export_run(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    run_id: Uuid,
) -> Reply<Option<String>> {
    let app = window.app_handle().clone();
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id, JobKind::Product)?;
        let job = &guard.0;
        let (root, run) = read_run(&project, run_id)?;
        let Some(folder) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let parent = folder
            .into_path()
            .map_err(|_| "INVALID_EXPORT")?
            .canonicalize()
            .map_err(|_| "INVALID_EXPORT")?;
        let dest = parent.join(format!("OpenVietGIS-products-{run_id}"));
        if dest.exists() || parent.starts_with(&project) {
            return Err("INVALID_EXPORT");
        }
        let stage = tempfile::Builder::new()
            .prefix(".photo-export-")
            .tempdir_in(&parent)
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        let files = fs::read_dir(&root)
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .take(65)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        if files.len() > 64 {
            return Err("RESOURCE_LIMIT");
        }
        job.total_files.store(files.len() as u64, Ordering::Release);
        for (i, e) in files.iter().enumerate() {
            if job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err() {
                return Err("CANCELLED");
            }
            if !fs::symlink_metadata(e.path())
                .map_err(|_| "STORAGE_UNAVAILABLE")?
                .file_type()
                .is_file()
            {
                return Err("INVALID_PHOTO_ROOT");
            }
            let copied = fs::copy(e.path(), stage.path().join(e.file_name()))
                .map_err(|_| "STORAGE_UNAVAILABLE")?;
            let listed = run
                .manifest
                .products
                .iter()
                .find(|p| e.file_name().to_str() == Some(p.file.as_str()));
            if listed.is_some_and(|p| p.bytes != copied) {
                return Err("INVALID_PHOTO_RECEIPT");
            }
            job.completed.store(i as u64 + 1, Ordering::Release);
        }
        if dest.exists() {
            return Err("INVALID_EXPORT");
        }
        fs::rename(stage.path(), &dest).map_err(|_| "STORAGE_UNAVAILABLE")?;
        Ok(Some(
            dest.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ))
    })
    .await
}

/// New project layer from `Contours.geojson` (WGS 84 lon/lat, one feature per level).
#[tauri::command]
pub async fn desktop_photo_add_contours(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    run_id: Uuid,
) -> Reply<LayerInfo> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let (root, run) = read_run(&project, run_id)?;
        let interval = run
            .manifest
            .options
            .contour_interval_m
            .filter(|_| run.manifest.contours_geojson)
            .ok_or("CONTOURS_NOT_AVAILABLE")?;
        let short = run_id.to_string();
        let layer = h.create_layer(
            handle,
            format!("Đường đồng mức {interval} m · {}", &short[..8]),
            None,
        )?;
        let opened = h.open_layer(handle, layer.id)?;
        let imported = h.import_geojson(opened.handle, &root.join("Contours.geojson"));
        let closed = h.close(opened.handle);
        imported?;
        closed?;
        Ok(layer)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovg_processing::photogrammetry::{las14, product_crs};

    /// Our LAS 1.4 writer read by an independent reader (las-rs), then LAZ.
    #[test]
    fn las14_reads_back_and_compresses_to_laz() {
        let dir = tempfile::tempdir().unwrap();
        let (las_path, laz_path) = (dir.path().join("a.las"), dir.path().join("a.laz"));
        let wkt = product_crs::wkt(32648).unwrap();
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&las_path)
            .unwrap();
        let mut w = las14::Writer::new(f, &wkt, 0.001, [600000., 1200000., 0.]).unwrap();
        for i in 0..2500u32 {
            let v = f64::from(i);
            w.push(las14::Point {
                xyz: [600000. + v * 0.25, 1200000. + v * 0.5, 10. + v * 0.001],
                rgb: [(i % 256) as u16 * 257, 0, 65535],
                class: if i % 3 == 0 {
                    las14::GROUND
                } else {
                    las14::UNCLASSIFIED
                },
            })
            .unwrap();
        }
        w.finish().unwrap();
        let mut r = las::Reader::from_path(&las_path).unwrap();
        assert_eq!(r.header().number_of_points(), 2500);
        assert_eq!(r.header().version(), las::Version::new(1, 4));
        assert!(r.header().has_wkt_crs());
        let p = r.read_point().unwrap().unwrap();
        assert_eq!((p.x, p.y, p.z), (600000., 1200000., 10.));
        assert_eq!(p.classification, las::point::Classification::Ground);
        assert_eq!(p.color.unwrap().blue, 65535);
        assert_eq!(
            r.read_point().unwrap().unwrap().classification,
            las::point::Classification::Unclassified
        );
        let (bytes, sha) = compress(&las_path, &laz_path, &AtomicBool::new(false)).unwrap();
        assert_eq!(bytes, fs::metadata(&laz_path).unwrap().len());
        assert!(bytes < fs::metadata(&las_path).unwrap().len());
        assert_eq!(sha.len(), 64);
        let mut z = las::Reader::from_path(&laz_path).unwrap();
        let last = z.points().last().unwrap().unwrap();
        assert!((last.x - (600000. + 2499. * 0.25)).abs() < 1e-6);
        // 2499 % 3 == 0: ground.
        assert_eq!(last.classification, las::point::Classification::Ground);
        let cancelled = compress(&las_path, &dir.path().join("b.laz"), &AtomicBool::new(true));
        assert_eq!(cancelled.err(), Some("CANCELLED"));
    }
}
