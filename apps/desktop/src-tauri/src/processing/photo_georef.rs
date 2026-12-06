//! SPEC 096 desktop IPC: camera reference metadata, PPK priors, user geoid grids,
//! GCP mark suggestions and the "Tối ưu camera" job. Mounted inside
//! `photo_workspace` to reuse its trusted receipt and storage helpers.
use super::{read_dataset, read_json, sparse_receipt, write_new};
use crate::{host::Host, Reply};
use ovg_processing::photogrammetry::{
    colmap_model::View,
    exif::Sensor,
    flight,
    geodesy::Height,
    georef::{self, CameraPrior, Gcp, Settings},
    georef_io::{self, CameraRef, Geoid, GeoidInfo, PpkOptions, PpkPriors},
    ortho::Ground,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

/// Inputs kept per sparse run (`ppk.json`) and user geoid grids (`geoid/<sha>.gtx`).
const ROOT: &str = "photogrammetry-georef";
/// One folder per optimization: model-text/, report.json, georef.json, request.json.
const RUNS: &str = "photogrammetry-optimized";
const GEOID_CAP: u64 = 256 << 20;
const RECEIPT_CAP: u64 = 16 << 20;
const MAX_WORK_BYTES: u64 = 3 << 30;

/// Registered views of a sparse run whose input is the current staged dataset.
fn model(project: &Path, sparse_id: Uuid, cancel: &AtomicBool) -> Result<(PathBuf, String, u32, Vec<View>), &'static str> {
    let q = sparse_receipt(project, sparse_id)?;
    let d = read_dataset(project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
    if d.manifest_sha256 != q.input_sha256 {
        return Err("PHOTO_MODEL_MISMATCH");
    }
    let root = project.join("photogrammetry-reconstruction").join(sparse_id.to_string());
    let m = flight::reopen_model(&root, &q.model_sha256, q.registered, cancel).map_err(|_| "PHOTO_MODEL_REOPEN_FAILED")?;
    Ok((root, q.model_sha256, d.count, m.views))
}
fn refs(h: &Host, handle: Uuid, project: &Path, count: u32, views: &[View], cancel: &AtomicBool) -> Result<Vec<CameraRef>, &'static str> {
    let stop = || cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
    georef_io::camera_refs(&project.join("photogrammetry-input").join("images"), count, views, stop).map_err(georef_io::Error::code)
}
/// Project-owned folder `photogrammetry-georef/<sub>`, created on demand.
fn store(project: &Path, sub: &str) -> Result<PathBuf, &'static str> {
    let mut p = project.to_path_buf();
    for part in [ROOT, sub] {
        p.push(part);
        match fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&p).map_err(|_| "STORAGE_UNAVAILABLE")?,
            _ => return Err("INVALID_PHOTO_ROOT"),
        }
    }
    Ok(p)
}
fn json<T: Serialize>(v: &T) -> Result<Vec<u8>, &'static str> {
    serde_json::to_vec_pretty(v).map_err(|_| "GEOREF_INVALID_INPUT")
}
/// Replace a JSON file atomically.
fn save_json<T: Serialize>(path: &Path, v: &T) -> Result<(), &'static str> {
    use std::io::Write;
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_file() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err("INVALID_PHOTO_ROOT"),
    }
    let mut t = tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_PHOTO_ROOT")?).map_err(|_| "STORAGE_UNAVAILABLE")?;
    t.write_all(&json(v)?).map_err(|_| "STORAGE_UNAVAILABLE")?;
    t.as_file().sync_all().map_err(|_| "STORAGE_UNAVAILABLE")?;
    t.persist(path).map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok(())
}
fn read_picked<E>(p: Result<PathBuf, E>, cap: u64) -> Result<Vec<u8>, &'static str> {
    georef_io::read_file(&p.map_err(|_| "GEOREF_INVALID_INPUT")?, cap, false).map_err(georef_io::Error::code)
}
pub(crate) fn load_geoid(project: &Path, sha: &str) -> Result<Geoid, &'static str> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return Err("GEOREF_INVALID_INPUT");
    }
    let path = project.join(ROOT).join("geoid").join(format!("{sha}.gtx"));
    let b = georef_io::read_file(&path, GEOID_CAP, false).map_err(|_| "GEOREF_GEOID_MISSING")?;
    let g = Geoid::parse(&b).map_err(georef_io::Error::code)?;
    if g.sha256 != sha {
        return Err("GEOREF_GEOID_MISSING");
    }
    Ok(g)
}

#[tauri::command]
pub async fn desktop_photo_georef_cameras(window: WebviewWindow, host: State<'_, Host>, handle: Uuid, sparse_id: Uuid) -> Reply<Vec<CameraRef>> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let cancel = AtomicBool::new(false);
        let (_, _, count, views) = model(&project, sparse_id, &cancel)?;
        refs(&h, handle, &project, count, &views, &cancel)
    })
    .await
}
/// Pick an RTKLIB `.pos` (and a DJI `Timestamp.MRK` when `options.mrk`), build
/// PPK priors for every staged photo and keep them as `ppk.json` for the job.
#[tauri::command]
pub async fn desktop_photo_georef_ppk(window: WebviewWindow, host: State<'_, Host>, handle: Uuid, sparse_id: Uuid, options: PpkOptions) -> Reply<Option<PpkPriors>> {
    let app = window.app_handle().clone();
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let cancel = AtomicBool::new(false);
        let (_, _, count, views) = model(&project, sparse_id, &cancel)?;
        let Some(pos) = app.dialog().file().add_filter("RTKLIB .pos", &["pos"]).blocking_pick_file() else {
            return Ok(None);
        };
        let pos = read_picked(pos.into_path(), 256 << 20)?;
        let mrk = if options.mrk {
            let Some(m) = app.dialog().file().add_filter("DJI Timestamp.MRK", &["MRK", "mrk"]).blocking_pick_file() else {
                return Ok(None);
            };
            Some(read_picked(m.into_path(), 16 << 20)?)
        } else {
            None
        };
        let refs = refs(&h, handle, &project, count, &views, &cancel)?;
        let r = georef_io::ppk_priors(&pos, mrk.as_deref(), &refs, options).map_err(georef_io::Error::code)?;
        h.generation(handle)?;
        save_json(&store(&project, &sparse_id.to_string())?.join("ppk.json"), &r)?;
        Ok(Some(r))
    })
    .await
}
/// Pick a user geoid grid (GTX); it is copied into the project by content hash.
#[tauri::command]
pub async fn desktop_photo_georef_geoid(window: WebviewWindow, host: State<'_, Host>, handle: Uuid) -> Reply<Option<GeoidInfo>> {
    let app = window.app_handle().clone();
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let Some(f) = app.dialog().file().add_filter("Geoid grid (GTX)", &["gtx"]).blocking_pick_file() else {
            return Ok(None);
        };
        let b = read_picked(f.into_path(), GEOID_CAP)?;
        let g = Geoid::parse(&b).map_err(georef_io::Error::code)?;
        let path = store(&project, "geoid")?.join(format!("{}.gtx", g.sha256));
        h.generation(handle)?;
        if fs::symlink_metadata(&path).is_err() {
            write_new(&path, &b)?;
        }
        Ok(Some(g.info()))
    })
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorSource {
    None,
    Metadata,
    Ppk,
}
/// GCP targets are in `settings.gcp_crs`; marks are on the undistorted model images.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeorefRequest {
    pub settings: Settings,
    pub gcps: Vec<Gcp>,
    pub prior_source: PriorSource,
    /// Overrides the metadata height kind (DJI RTK ellipsoidal, else orthometric).
    pub metadata_height: Option<Height>,
    pub geoid_sha256: Option<String>,
}
struct Inputs {
    root: PathBuf,
    model_sha256: String,
    views: Vec<View>,
    priors: Vec<CameraPrior>,
    geoid: Option<Geoid>,
    /// EXIF camera per image name; read only when `inputs` is asked for it.
    sensors: HashMap<String, Sensor>,
}
fn inputs(h: &Host, handle: Uuid, project: &Path, sparse_id: Uuid, r: &GeorefRequest, cancel: &AtomicBool, read_sensors: bool) -> Result<Inputs, &'static str> {
    if r.gcps.len() > 1024 || r.gcps.iter().any(|g| g.marks.len() > 256) {
        return Err("RESOURCE_LIMIT");
    }
    let (root, model_sha256, count, views) = model(project, sparse_id, cancel)?;
    let cams = if read_sensors || r.prior_source == PriorSource::Metadata { refs(h, handle, project, count, &views, cancel)? } else { Vec::new() };
    let priors = match r.prior_source {
        PriorSource::None => Vec::new(),
        PriorSource::Metadata => georef_io::metadata_priors(&cams, r.metadata_height),
        PriorSource::Ppk => {
            let path = project.join(ROOT).join(sparse_id.to_string()).join("ppk.json");
            read_json::<PpkPriors>(&path, 64 << 20).map_err(|_| "GEOREF_PPK_MISSING")?.priors
        }
    };
    let geoid = r.geoid_sha256.as_deref().map(|s| load_geoid(project, s)).transpose()?;
    let sensors = cams.into_iter().map(|c| (c.name, c.sensor)).collect();
    Ok(Inputs { root, model_sha256, views, priors, geoid, sensors })
}
#[derive(Serialize)]
pub struct SuggestedMark {
    pub view_id: u32,
    pub pixel: [f64; 2],
}
#[derive(Serialize)]
pub struct Suggestion {
    pub id: String,
    pub images: Vec<SuggestedMark>,
}
/// Where each GCP should appear in unmarked images: triangulated from its marks,
/// else projected from its surveyed position through the current model alignment.
#[tauri::command]
pub async fn desktop_photo_georef_suggest(window: WebviewWindow, host: State<'_, Host>, handle: Uuid, sparse_id: Uuid, request: GeorefRequest) -> Reply<Vec<Suggestion>> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let i = inputs(&h, handle, &project, sparse_id, &request, &AtomicBool::new(false), false)?;
        let grid = i.geoid.as_ref().map(Geoid::grid);
        let s = &request.settings;
        let fa = georef::model_alignment(&i.views, &request.gcps, &i.priors, s, grid.as_ref()).ok();
        let out = request
            .gcps
            .iter()
            .map(|g| {
                let x = fa.as_ref().and_then(|(f, a)| georef::model_point(f, a, s.gcp_crs, g.target, grid.as_ref()).ok());
                let images = georef::suggest(&i.views, &g.marks, x).into_iter().map(|(view_id, pixel)| SuggestedMark { view_id, pixel }).collect();
                Suggestion { id: g.id.clone(), images }
            })
            .collect();
        h.generation(handle)?;
        Ok(out)
    })
    .await
}

/// The single running optimization: (project handle, job id, cancel flag).
static RUNNING: Mutex<Option<(Uuid, Uuid, Arc<AtomicBool>)>> = Mutex::new(None);
struct Running(Arc<AtomicBool>);
impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(mut s) = RUNNING.lock() {
            if s.as_ref().is_some_and(|v| Arc::ptr_eq(&v.2, &self.0)) {
                *s = None;
            }
        }
    }
}
/// Whether an optimization holds its slot; the shared photo jobs refuse to start meanwhile.
pub(crate) fn running() -> bool {
    RUNNING.lock().map_or(true, |s| s.is_some())
}
fn start(handle: Uuid, id: Uuid) -> Result<Running, &'static str> {
    let mut s = RUNNING.lock().map_err(|_| "SESSION_FAILED")?;
    // Checked while holding RUNNING: a shared job takes its slot before checking this one.
    if s.is_some() || super::slot_taken() {
        return Err("PHOTO_JOB_BUSY");
    }
    let c = Arc::new(AtomicBool::new(false));
    *s = Some((handle, id, c.clone()));
    Ok(Running(c))
}
/// Completed run folders (named by job id). Staging folders are swept: callers hold
/// the single job slot and create their own staging afterwards, so a `.optimize-*`
/// found here was left by a crashed or killed run.
fn completed_runs(runs: &Path) -> Result<usize, &'static str> {
    let mut n = 0;
    for e in fs::read_dir(runs).map_err(|_| "STORAGE_UNAVAILABLE")? {
        let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if name.starts_with(".optimize-") {
            // Best effort: one that cannot be removed now is still not counted.
            let _ = fs::remove_dir_all(e.path());
        } else if Uuid::parse_str(&name).is_ok() {
            n += 1;
        }
    }
    Ok(n)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub job_id: Uuid,
    pub sparse_id: Uuid,
    pub model_sha256: String,
    pub prior_source: PriorSource,
    pub priors: usize,
    pub report: georef::Report,
}
#[tauri::command]
pub async fn desktop_photo_georef_optimize(window: WebviewWindow, host: State<'_, Host>, handle: Uuid, id: Uuid, sparse_id: Uuid, request: GeorefRequest) -> Reply<Receipt> {
    crate::run(window, host.inner().clone(), move |h| {
        if id.is_nil() {
            return Err("INVALID_PHOTO_JOB");
        }
        let project = h.photo_project_dir(handle)?;
        let running = start(handle, id)?;
        let cancel = &*running.0;
        let generation = h.generation(handle)?;
        let stop = || cancel.load(Ordering::Acquire) || h.generation(handle).ok().as_ref() != Some(&generation);
        // Free intrinsics are grouped per EXIF camera.
        let i = inputs(&h, handle, &project, sparse_id, &request, cancel, request.settings.free.iter().any(|v| *v))?;
        let tracks = georef_io::load_tracks(&i.root, &i.views, request.settings.max_points).map_err(georef_io::Error::code)?;
        let grid = i.geoid.as_ref().map(Geoid::grid);
        let geoid = grid.as_ref().zip(i.geoid.as_ref()).map(|(g, s)| (g, s.sha256.as_str()));
        let out = georef::run(&i.views, &tracks, &request.gcps, &i.priors, &i.sensors, &request.settings, geoid, MAX_WORK_BYTES, &stop).map_err(georef::Error::code)?;
        let runs = project.join(RUNS);
        fs::create_dir_all(&runs).map_err(|_| "STORAGE_UNAVAILABLE")?;
        if !fs::symlink_metadata(&runs).map_err(|_| "STORAGE_UNAVAILABLE")?.file_type().is_dir() {
            return Err("INVALID_PHOTO_ROOT");
        }
        if completed_runs(&runs)? >= 32 {
            return Err("PHOTO_OPTIMIZE_LIMIT");
        }
        let stage = tempfile::Builder::new().prefix(".optimize-").tempdir_in(&runs).map_err(|_| "STORAGE_UNAVAILABLE")?;
        let text = stage.path().join("model-text");
        fs::create_dir(&text).map_err(|_| "STORAGE_UNAVAILABLE")?;
        write_new(&text.join("cameras.txt"), out.cameras_txt.as_bytes())?;
        write_new(&text.join("images.txt"), out.images_txt.as_bytes())?;
        write_new(&text.join("points3D.txt"), out.points_txt.as_bytes())?;
        let receipt = Receipt { job_id: id, sparse_id, model_sha256: i.model_sha256, prior_source: request.prior_source, priors: i.priors.len(), report: out.report };
        write_new(&stage.path().join("report.json"), &json(&receipt.report)?)?;
        write_new(&stage.path().join("georef.json"), &json(&receipt.report.manifest())?)?;
        write_new(&stage.path().join("request.json"), &json(&request)?)?;
        write_new(&stage.path().join("receipt.json"), &json(&receipt)?)?;
        if stop() {
            return Err("CANCELLED");
        }
        let dest = runs.join(id.to_string());
        if fs::symlink_metadata(&dest).is_ok() {
            return Err("PHOTO_JOB_EXISTS");
        }
        fs::rename(stage.path(), &dest).map_err(|_| "STORAGE_UNAVAILABLE")?;
        Ok(receipt)
    })
    .await
}
#[tauri::command]
pub fn desktop_photo_georef_cancel(window: WebviewWindow, host: State<'_, Host>, handle: Uuid, id: Uuid) -> Reply<()> {
    crate::trusted(&window)?;
    host.generation(handle).map_err(str::to_owned)?;
    let s = RUNNING.lock().map_err(|_| "SESSION_FAILED".to_owned())?;
    if let Some(v) = s.as_ref().filter(|v| v.0 == handle && v.1 == id) {
        v.2.store(true, Ordering::Release);
    }
    Ok(())
}
#[tauri::command]
pub async fn desktop_photo_georef_list(window: WebviewWindow, host: State<'_, Host>, handle: Uuid) -> Reply<Vec<Receipt>> {
    crate::run(window, host.inner().clone(), move |h| {
        let runs = h.photo_project_dir(handle)?.join(RUNS);
        match fs::symlink_metadata(&runs) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Ok(m) if m.file_type().is_dir() => {}
            _ => return Err("INVALID_PHOTO_ROOT"),
        }
        let mut out = Vec::new();
        for e in fs::read_dir(&runs).map_err(|_| "STORAGE_UNAVAILABLE")?.take(64) {
            let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
            let Some(id) = e.file_name().to_str().and_then(|n| Uuid::parse_str(n).ok()) else {
                continue;
            };
            let q: Receipt = read_json(&runs.join(id.to_string()).join("receipt.json"), RECEIPT_CAP)?;
            if q.job_id != id {
                return Err("INVALID_PHOTO_RECEIPT");
            }
            out.push(q);
        }
        out.sort_by_key(|q| q.job_id);
        Ok(out)
    })
    .await
}
/// SPEC 100: one completed run with the request it ran with.
pub(crate) fn completed(project: &Path, id: Uuid) -> Result<(Receipt, GeorefRequest), &'static str> {
    let runs = project.join(RUNS);
    let root = runs.join(id.to_string());
    for p in [&runs, &root] {
        if !fs::symlink_metadata(p).map_err(|_| "INVALID_PHOTO_RECEIPT")?.file_type().is_dir() {
            return Err("INVALID_PHOTO_RECEIPT");
        }
    }
    let q: Receipt = read_json(&root.join("receipt.json"), RECEIPT_CAP)?;
    let r: GeorefRequest = read_json(&root.join("request.json"), RECEIPT_CAP)?;
    if q.job_id != id || r.settings.output_crs != q.report.output_crs || r.settings.gcp_crs != q.report.gcp_crs {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok((q, r))
}
/// SPEC 100: a completed run as the georeference of a dense job and its products.
pub(crate) struct OptimizedRun {
    pub sparse_id: Uuid,
    pub model_sha256: String,
    /// `model-text/` of the run: its cameras in `ground.frame`.
    pub text: PathBuf,
    pub ground: Ground,
    pub georef_sha256: String,
    pub epsg: u16,
    pub vertical_datum: String,
}
/// SHA-256 of a completed run's georef.json, which must be its receipt's manifest;
/// the digest binds dense jobs, products and reports to the run.
pub(crate) fn georef_sha256(project: &Path, q: &Receipt) -> Result<String, &'static str> {
    let path = project.join(RUNS).join(q.job_id.to_string()).join("georef.json");
    let manifest = georef_io::read_file(&path, 1 << 20, false).map_err(georef_io::Error::code)?;
    if manifest != json(&q.report.manifest())? {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok(georef_io::sha256(&manifest))
}
pub(crate) fn optimized_run(project: &Path, id: Uuid) -> Result<OptimizedRun, &'static str> {
    let (q, _) = completed(project, id)?;
    let root = project.join(RUNS).join(id.to_string());
    let georef_sha256 = georef_sha256(project, &q)?;
    let crs = q.report.output_crs;
    // Like every dense preview and product, the output must be a WGS 84 / UTM zone.
    let epsg = u16::try_from(crs.epsg)
        .ok()
        .filter(|e| (32601..=32660).contains(e) || (32701..=32760).contains(e))
        .ok_or("PHOTO_DENSE_REQUIRES_UTM")?;
    let geoid = match (crs.height == q.report.frame.height, &q.report.geoid_sha256) {
        (true, _) => None,
        (false, Some(sha)) => Some(Arc::new(load_geoid(project, sha)?)),
        (false, None) => return Err("GEOREF_GEOID_MISSING"),
    };
    let vertical_datum = match (crs.height, &q.report.geoid_sha256) {
        (Height::Ellipsoidal, _) => "WGS84 ellipsoidal".to_owned(),
        (Height::Orthometric, Some(sha)) => format!("orthometric, geoid grid {sha}"),
        (Height::Orthometric, None) => "orthometric".to_owned(),
    };
    Ok(OptimizedRun {
        sparse_id: q.sparse_id,
        model_sha256: q.model_sha256,
        text: root.join("model-text"),
        ground: Ground { frame: q.report.frame, crs, geoid },
        georef_sha256,
        epsg,
        vertical_datum,
    })
}
impl PriorSource {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "Không dùng",
            Self::Metadata => "Vị trí trong ảnh (EXIF/XMP)",
            Self::Ppk => "PPK",
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_job_at_a_time_and_strict_request() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let r = start(a, b).unwrap();
        assert_eq!(start(a, Uuid::new_v4()).err(), Some("PHOTO_JOB_BUSY"));
        drop(r);
        drop(start(a, b).unwrap());
        let ok = r#"{"settings":{"gcp_crs":{"epsg":5897,"height":"orthometric"},"output_crs":{"epsg":5897,"height":"orthometric"},"free":[true,true,true,false,false,false,false,false],"camera_priors":true,"tie_sigma_px":1.0,"max_iterations":30,"max_points":200000},"gcps":[{"id":"G1","role":"control","target":[583174.6,2323049.8,0.7],"sigma_xy_m":0.02,"sigma_z_m":0.03,"marks":[{"view_id":1,"pixel":[10.5,20.5],"sigma_px":0.5}]}],"prior_source":"metadata","metadata_height":null,"geoid_sha256":null}"#;
        let r: GeorefRequest = serde_json::from_str(ok).unwrap();
        assert_eq!((r.prior_source, r.gcps[0].marks[0].view_id), (PriorSource::Metadata, 1));
        assert!(serde_json::from_str::<GeorefRequest>(&ok.replace("\"gcps\"", "\"extra\":1,\"gcps\"")).is_err());
        assert!(serde_json::from_str::<GeorefRequest>(&ok.replace("\"control\"", "\"anchor\"")).is_err());
    }
    #[test]
    fn run_limit_counts_completed_runs_and_sweeps_crashed_staging() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join(Uuid::new_v4().to_string())).unwrap();
        fs::create_dir_all(t.path().join(".optimize-abc").join("model-text")).unwrap();
        fs::write(t.path().join("notes.txt"), b"x").unwrap();
        assert_eq!(completed_runs(t.path()), Ok(1));
        assert!(!t.path().join(".optimize-abc").exists());
        assert!(t.path().join("notes.txt").exists());
    }
}
