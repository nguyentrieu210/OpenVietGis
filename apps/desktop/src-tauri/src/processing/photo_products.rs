//! Survey deliverables (spec 097): DSM/DTM COGs, contours, orthomosaic COG and
//! LAS/LAZ/PLY built inside the project from a dense product, exported as a
//! copy, and contours added to the project as a vector layer.
use super::{
    acquire, active, alignment_path, cloud_path, georef, product, qualify_gcp, read_json,
    sparse_receipt, write_new, AlignmentReceipt, GcpFile, JobKind, SparseProgress,
    ALIGNMENT_RECEIPT_LIMIT,
};
use crate::{
    host::{Host, LayerInfo},
    Reply,
};
use ovg_processing::photogrammetry::{flight, ortho::Grid, products};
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

/// Written next to an export so the shared Cloud Drive panel can prove that a selected file
/// is this verified product before uploading it. It is an integrity check for the user's own
/// handoff, not an authorization: the server still checks rights and its own checksums.
const CLOUD_RECEIPT: &str = "openvietgis-cloud-receipt.json";
const MIB: u64 = 1 << 20;

/// Same multipart sizing as `cloudPartSize` in `packages/client-sdk/src/cloud-upload.ts`
/// (shared test vectors keep them equal): 16 MiB parts, grown in whole MiB only past
/// 10,000 parts, `None` above 64 MiB parts or for an empty file.
fn cloud_part_bytes(total: u64) -> Option<u64> {
    if total == 0 {
        return None;
    }
    let size = (16 * MIB).max(total.div_ceil(10_000).div_ceil(MIB) * MIB);
    (size <= 64 * MIB).then_some(size)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct CloudPart {
    number: u32,
    size: u64,
    checksum_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct CloudReceiptItem {
    file: String,
    kind: String,
    bytes: u64,
    sha256: String,
    part_bytes: u64,
    parts: Vec<CloudPart>,
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Whole-file SHA-256 (hex) and per-part SHA-256 (base64) in one pass with a 1 MiB buffer.
fn hash_parts(path: &Path, part_bytes: u64) -> Result<(u64, String, Vec<CloudPart>), &'static str> {
    use std::io::Read;
    let mut file = File::open(path).map_err(|_| "STORAGE_UNAVAILABLE")?;
    let mut buf = vec![0u8; MIB as usize];
    let (mut whole, mut part) = (Sha256::new(), Sha256::new());
    let (mut total, mut filled) = (0u64, 0u64);
    let mut parts = Vec::new();
    fn finish(part: &mut Sha256, filled: u64, parts: &mut Vec<CloudPart>) {
        parts.push(CloudPart {
            number: u32::try_from(parts.len() + 1).unwrap_or(u32::MAX),
            size: filled,
            checksum_sha256: base64(&part.finalize_reset()),
        });
    }
    loop {
        let want = buf
            .len()
            .min(usize::try_from(part_bytes - filled).unwrap_or(usize::MAX));
        let n = file
            .read(&mut buf[..want])
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        if n == 0 {
            break;
        }
        whole.update(&buf[..n]);
        part.update(&buf[..n]);
        total += n as u64;
        filled += n as u64;
        if filled == part_bytes {
            finish(&mut part, filled, &mut parts);
            filled = 0;
        }
    }
    if filled > 0 {
        finish(&mut part, filled, &mut parts);
    }
    Ok((total, format!("{:x}", whole.finalize()), parts))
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

/// Completed runs (UUID-named, published by the final rename); a damaged run
/// is not listed. With `sweep`, `.products-*` staging left by a crash or a
/// delete is removed: only call it holding the photo job lock.
// shortcut: the job lock is per process; a second app instance building in the same project would lose its staging. Needs a project file lock.
fn runs(project: &Path, sweep: bool) -> Result<Vec<ProductRun>, &'static str> {
    let base = project.join(RUNS);
    match fs::symlink_metadata(&base) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Ok(m) if m.file_type().is_dir() => {}
        _ => return Err("INVALID_PHOTO_ROOT"),
    }
    let mut out = Vec::new();
    for e in fs::read_dir(&base).map_err(|_| "STORAGE_UNAVAILABLE")? {
        let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        if sweep && name.starts_with(".products-") {
            let _ = fs::remove_dir_all(e.path());
        } else if let Ok(id) = Uuid::parse_str(&name) {
            if let Ok((_, run)) = read_run(project, id) {
                out.push(run);
            }
        }
    }
    out.sort_by_key(|r| r.job_id);
    Ok(out)
}

/// One rename takes the run out of the list; what a failed removal leaves is
/// staging that the next build sweeps.
fn delete_run(project: &Path, id: Uuid) -> Result<(), &'static str> {
    let (root, _) = read_run(project, id)?;
    let trash = tempfile::Builder::new()
        .prefix(".products-")
        .tempdir_in(project.join(RUNS))
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    fs::rename(&root, trash.path().join("run")).map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok(())
}

/// The picked folder, canonical, refused inside the project. Both sides are
/// canonicalized: on Windows the picked one becomes `\\?\C:\…`.
fn export_parent(project: &Path, picked: &Path) -> Result<PathBuf, &'static str> {
    let parent = picked.canonicalize().map_err(|_| "INVALID_EXPORT")?;
    if parent.starts_with(project.canonicalize().map_err(|_| "INVALID_EXPORT")?) {
        return Err("INVALID_EXPORT");
    }
    Ok(parent)
}

/// Copy every file of a run into `to`. Each listed product must be present
/// and its copy must match the recorded size and SHA-256. Returns the cloud upload plan of
/// each verified copy that fits the multipart limits, from the same read.
fn copy_run(
    root: &Path,
    run: &ProductRun,
    to: &Path,
    stopped: impl Fn() -> bool,
    progress: impl Fn(u64, u64),
) -> Result<Vec<CloudReceiptItem>, &'static str> {
    let files = fs::read_dir(root)
        .map_err(|_| "STORAGE_UNAVAILABLE")?
        .take(65)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    if files.len() > 64 {
        return Err("RESOURCE_LIMIT");
    }
    progress(0, files.len() as u64);
    let mut listed = 0;
    let mut receipt = Vec::new();
    for (i, e) in files.iter().enumerate() {
        if stopped() {
            return Err("CANCELLED");
        }
        if !fs::symlink_metadata(e.path())
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .file_type()
            .is_file()
        {
            return Err("INVALID_PHOTO_ROOT");
        }
        let copy = to.join(e.file_name());
        fs::copy(e.path(), &copy).map_err(|_| "STORAGE_UNAVAILABLE")?;
        if let Some(p) = run
            .manifest
            .products
            .iter()
            .find(|p| e.file_name().to_str() == Some(p.file.as_str()))
        {
            let part_bytes = cloud_part_bytes(p.bytes);
            let (bytes, sha, parts) = match part_bytes {
                Some(size) => hash_parts(&copy, size)?,
                None => sha256(&copy).map(|(bytes, sha)| (bytes, sha, Vec::new()))?,
            };
            if bytes != p.bytes || sha != p.sha256 {
                return Err("INVALID_PHOTO_RECEIPT");
            }
            if let Some(part_bytes) = part_bytes {
                receipt.push(CloudReceiptItem {
                    file: p.file.clone(),
                    kind: p.kind.clone(),
                    bytes,
                    sha256: sha,
                    part_bytes,
                    parts,
                });
            }
            listed += 1;
        }
        progress(i as u64 + 1, files.len() as u64);
    }
    if listed != run.manifest.products.len() {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok(receipt)
}

/// The export's cloud receipt: only products whose copy was just verified.
fn cloud_receipt(run: &ProductRun, items: Vec<CloudReceiptItem>) -> serde_json::Value {
    serde_json::json!({
        "format": "openvietgis.cloud-upload-receipt",
        "version": 1,
        "run_id": run.job_id,
        "epsg": run.manifest.epsg,
        "items": items,
    })
}

/// New layer filled from a GeoJSON file. On failure the closed, empty layer
/// is removed so a retry does not leave another one behind.
fn add_layer(
    h: &Host,
    handle: Uuid,
    project: &Path,
    name: String,
    geojson: &Path,
) -> Result<LayerInfo, &'static str> {
    let layer = h.create_layer(handle, name, None)?;
    let opened = h.open_layer(handle, layer.id);
    let imported = match &opened {
        Ok(o) => h.import_geojson(o.handle, geojson).map(|_| ()),
        Err(e) => Err(*e),
    };
    let closed = opened.map_or(Ok(()), |o| h.close(o.handle));
    if imported.is_err() && closed.is_ok() {
        // `layers/<id>` as in Host::layers_dir; renamed first so a partial removal is never listed as a layer.
        let layers = project.join("layers");
        let gone = layers.join(format!(".removed-{}", layer.id));
        if fs::rename(layers.join(layer.id.to_string()), &gone).is_ok() {
            let _ = fs::remove_dir_all(gone);
        }
    }
    imported?;
    closed?;
    Ok(layer)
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
/// The GCP alignment is requalified first, or the "Tối ưu camera" run is checked
/// against the dense receipt (SPEC 100); nothing is kept unless every file was
/// read back.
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
        let (sparse_id, gcp, run) = match (p.alignment_id, p.optimized_id) {
            (Some(aid), None) => {
                let aroot = alignment_path(&project, aid)?;
                let a: AlignmentReceipt =
                    read_json(&aroot.join("receipt.json"), ALIGNMENT_RECEIPT_LIMIT)?;
                let q: GcpFile = read_json(&aroot.join("gcp.json"), 2 << 20)?;
                if a.job_id != aid
                    || a.model_sha256 != p.model_sha256
                    || q.epsg != p.epsg
                    || q.vertical_datum != p.vertical_datum
                {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
                (a.sparse_id, Some(q), None)
            }
            (None, Some(oid)) => {
                // The run must still be the one the dense job recorded.
                let o = georef::optimized_run(&project, oid)?;
                if p.georef_sha256.as_ref() != Some(&o.georef_sha256)
                    || o.model_sha256 != p.model_sha256
                    || o.epsg != p.epsg
                    || o.vertical_datum != p.vertical_datum
                {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
                (o.sparse_id, None, Some(o))
            }
            _ => return Err("INVALID_PHOTO_RECEIPT"),
        };
        let sparse = sparse_receipt(&project, sparse_id)?;
        let model_root = project
            .join("photogrammetry-reconstruction")
            .join(sparse_id.to_string());
        let aligned = match &gcp {
            Some(q) => Some(qualify_gcp(&model_root, &sparse, q, &job.cancel)?),
            None => None,
        };
        let views = match &run {
            Some(o) => {
                let (views, sha) = flight::text_views(&o.text, sparse.registered)
                    .map_err(|_| "PHOTO_MODEL_REOPEN_FAILED")?;
                // The ortho must use the cameras the dense cloud and DSM were made with.
                if p.cameras_sha256.as_ref() != Some(&sha) {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
                views
            }
            None => Vec::new(),
        };
        let run_id = p.optimized_id.map(|v| v.to_string()).unwrap_or_default();
        let georef = match (&aligned, &run, p.cloud_offset) {
            (Some(a), None, None) => products::Georef::Gcp(a),
            (None, Some(o), Some(offset)) => products::Georef::Optimized {
                id: &run_id,
                georef_sha256: &o.georef_sha256,
                model_sha256: &o.model_sha256,
                views: &views,
                ground: &o.ground,
                offset,
                vertical_datum: &o.vertical_datum,
            },
            _ => return Err("INVALID_PHOTO_RECEIPT"),
        };
        let base = project.join(RUNS);
        fs::create_dir_all(&base).map_err(|_| "STORAGE_UNAVAILABLE")?;
        if !fs::symlink_metadata(&base)
            .map_err(|_| "STORAGE_UNAVAILABLE")?
            .file_type()
            .is_dir()
        {
            return Err("INVALID_PHOTO_ROOT");
        }
        if runs(&project, true)?.len() >= MAX_RUNS {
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
            georef,
            model_root: &model_root,
            registered: sparse.registered,
            cloud: &cloud_path(&root, &p),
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
        runs(&h.photo_project_dir(handle)?, false)
    })
    .await
}

/// Delete one run and its files, so the user can get below `MAX_RUNS`.
#[tauri::command]
pub async fn desktop_photo_delete_run(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    run_id: Uuid,
) -> Reply<()> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let _guard = acquire(handle, id, JobKind::Product)?;
        delete_run(&project, run_id)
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
        let parent = export_parent(&project, &folder.into_path().map_err(|_| "INVALID_EXPORT")?)?;
        let dest = parent.join(format!("OpenVietGIS-products-{run_id}"));
        if dest.exists() {
            return Err("INVALID_EXPORT");
        }
        let stage = tempfile::Builder::new()
            .prefix(".photo-export-")
            .tempdir_in(&parent)
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        let items = copy_run(
            &root,
            &run,
            stage.path(),
            || job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err(),
            |n, total| {
                job.total_files.store(total, Ordering::Release);
                job.completed.store(n, Ordering::Release);
            },
        )?;
        // A run file with the receipt's name would be overwritten; refuse instead.
        let receipt = stage.path().join(CLOUD_RECEIPT);
        if receipt.exists() {
            return Err("INVALID_PHOTO_ROOT");
        }
        let body = serde_json::to_vec_pretty(&cloud_receipt(&run, items))
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        fs::write(&receipt, body).map_err(|_| "STORAGE_UNAVAILABLE")?;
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
        add_layer(
            &h,
            handle,
            &project,
            format!("Đường đồng mức {interval} m · {}", &short[..8]),
            &root.join("Contours.geojson"),
        )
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

    fn sample(job_id: Uuid, products: Vec<products::Product>) -> ProductRun {
        ProductRun {
            job_id,
            product_id: Uuid::nil(),
            manifest: products::Manifest {
                version: 1,
                epsg: 32648,
                vertical_datum: "WGS84 ellipsoidal".into(),
                crs_wkt: String::new(),
                options: products::Options {
                    dsm_gsd: 0.1,
                    ortho_gsd: None,
                    dtm: false,
                    contour_interval_m: None,
                    las: false,
                    ply: false,
                },
                products,
                contours_geojson: false,
                optimized: None,
            },
        }
    }

    #[test]
    fn export_parent_refuses_the_project_in_any_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("p");
        fs::create_dir_all(project.join(RUNS)).unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        // Not canonical, like Host's root on Windows next to the dialog's `\\?\` path.
        let spelled = project.join("..").join("p");
        for p in [&project, &spelled] {
            assert_eq!(
                export_parent(p, &project.join(RUNS)).err(),
                Some("INVALID_EXPORT")
            );
            assert_eq!(export_parent(p, p).err(), Some("INVALID_EXPORT"));
        }
        assert_eq!(
            export_parent(&spelled, &dir.path().join("out")).unwrap(),
            dir.path().join("out").canonicalize().unwrap()
        );
    }

    #[test]
    fn only_completed_runs_count_and_staging_is_swept() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let base = project.join(RUNS);
        assert!(runs(project, true).unwrap().is_empty());
        let id = Uuid::new_v4();
        fs::create_dir_all(base.join(id.to_string())).unwrap();
        fs::write(
            base.join(id.to_string()).join("run.json"),
            serde_json::to_vec(&sample(id, vec![])).unwrap(),
        )
        .unwrap();
        fs::create_dir_all(base.join(".products-crashed").join("scratch")).unwrap();
        fs::create_dir(base.join(Uuid::new_v4().to_string())).unwrap(); // no run.json
        let listed = runs(project, false).unwrap();
        assert_eq!(listed.iter().map(|r| r.job_id).collect::<Vec<_>>(), [id]);
        assert!(base.join(".products-crashed").exists());
        assert_eq!(runs(project, true).unwrap().len(), 1);
        assert!(!base.join(".products-crashed").exists());
        delete_run(project, id).unwrap();
        assert!(runs(project, false).unwrap().is_empty());
        assert!(!base.join(id.to_string()).exists());
        assert_eq!(delete_run(project, id), Err("INVALID_PHOTO_ROOT"));
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    }

    #[test]
    fn export_copy_checks_size_sha256_and_presence() {
        let dir = tempfile::tempdir().unwrap();
        let (root, to) = (dir.path().join("run"), dir.path().join("out"));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("DSM.tif"), b"dsm").unwrap();
        fs::write(root.join("Contours.prj"), b"wkt").unwrap();
        let (bytes, sha256) = super::sha256(&root.join("DSM.tif")).unwrap();
        let dsm = products::Product {
            kind: "dsm".into(),
            file: "DSM.tif".into(),
            bytes,
            sha256,
            gsd: None,
            width: None,
            height: None,
            extent: [0.; 4],
            coverage: None,
            points: None,
            features: None,
        };
        let copy = |run: &ProductRun| {
            let _ = fs::remove_dir_all(&to);
            fs::create_dir(&to).unwrap();
            copy_run(&root, run, &to, || false, |_, _| {})
        };
        let mut run = sample(Uuid::nil(), vec![dsm.clone()]);
        // Only the verified product gets a cloud plan; the unlisted .prj does not.
        let items = copy(&run).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            (
                items[0].file.as_str(),
                items[0].kind.as_str(),
                items[0].bytes,
                items[0].part_bytes
            ),
            ("DSM.tif", "dsm", 3, 16 * MIB)
        );
        assert_eq!(items[0].sha256, dsm.sha256);
        assert_eq!(
            items[0].parts,
            [CloudPart {
                number: 1,
                size: 3,
                checksum_sha256: base64(&Sha256::digest(b"dsm"))
            }]
        );
        let receipt = cloud_receipt(&run, items);
        assert_eq!(receipt["format"], "openvietgis.cloud-upload-receipt");
        assert_eq!(receipt["items"][0]["parts"][0]["number"], 1);
        assert_eq!(fs::read(to.join("Contours.prj")).unwrap(), b"wkt");
        // Same size, different bytes.
        fs::write(root.join("DSM.tif"), b"dsM").unwrap();
        assert_eq!(copy(&run), Err("INVALID_PHOTO_RECEIPT"));
        fs::write(root.join("DSM.tif"), b"dsm").unwrap();
        run.manifest.products.push(products::Product {
            file: "DTM.tif".into(),
            ..dsm
        });
        assert_eq!(copy(&run), Err("INVALID_PHOTO_RECEIPT"));
        let stopped = copy_run(&root, &sample(Uuid::nil(), vec![]), &to, || true, |_, _| {});
        assert_eq!(stopped, Err("CANCELLED"));
    }

    #[test]
    fn cloud_part_sizing_matches_the_browser_helper_vectors() {
        // Same vectors as packages/client-sdk/tests/cloud-upload-helper.test.ts.
        assert_eq!(cloud_part_bytes(1), Some(16 * MIB));
        assert_eq!(cloud_part_bytes(10_000 * 16 * MIB), Some(16 * MIB));
        assert_eq!(cloud_part_bytes(10_000 * 16 * MIB + 1), Some(17 * MIB));
        assert_eq!(cloud_part_bytes(10_000 * 64 * MIB), Some(64 * MIB));
        assert_eq!(cloud_part_bytes(10_000 * 64 * MIB + 1), None);
        assert_eq!(cloud_part_bytes(0), None);
    }

    #[test]
    fn base64_and_part_hashes_follow_the_standard_vectors() {
        for (input, encoded) in [
            (&b""[..], ""),
            (&b"f"[..], "Zg=="),
            (&b"fo"[..], "Zm8="),
            (&b"foo"[..], "Zm9v"),
            (&b"foobar"[..], "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input), encoded);
        }
        assert_eq!(
            base64(&Sha256::digest(b"abc")),
            "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        fs::write(&path, b"0123456789").unwrap();
        let (bytes, sha, parts) = hash_parts(&path, 4).unwrap();
        assert_eq!((bytes, sha), super::sha256(&path).unwrap());
        let expect = |n, data: &[u8]| CloudPart {
            number: n,
            size: data.len() as u64,
            checksum_sha256: base64(&Sha256::digest(data)),
        };
        assert_eq!(
            parts,
            [expect(1, b"0123"), expect(2, b"4567"), expect(3, b"89")]
        );
        // An exact multiple of the part size has no empty trailing part.
        fs::write(&path, b"01234567").unwrap();
        assert_eq!(hash_parts(&path, 4).unwrap().2.len(), 2);
    }

    #[test]
    fn failed_contour_import_leaves_no_layer() {
        let dir = tempfile::tempdir().unwrap();
        let h = Host::new(dir.path().join("root")).unwrap();
        let w = h.open(h.create().unwrap().id).unwrap();
        let project = h.photo_project_dir(w.handle).unwrap();
        let (bad, good) = (
            dir.path().join("bad.geojson"),
            dir.path().join("good.geojson"),
        );
        fs::write(&bad, br#"{"type":"FeatureCollection","features":[]}"#).unwrap();
        fs::write(&good, br#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[106.7,11.0]},"properties":{"ELEV":1}}]}"#).unwrap();
        for _ in 0..2 {
            assert!(add_layer(&h, w.handle, &project, "c".into(), &bad).is_err());
        }
        assert!(h.list_layers(w.handle).unwrap().is_empty());
        assert_eq!(fs::read_dir(project.join("layers")).unwrap().count(), 0);
        let layer = add_layer(&h, w.handle, &project, "c".into(), &good).unwrap();
        let listed = h.list_layers(w.handle).unwrap();
        assert_eq!(listed.iter().map(|l| l.id).collect::<Vec<_>>(), [layer.id]);
        h.close(w.handle).unwrap();
    }
}
