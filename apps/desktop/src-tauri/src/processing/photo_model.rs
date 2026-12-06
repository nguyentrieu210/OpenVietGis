//! SPEC 098 Desktop photo model: Build Mesh + Build Texture from a verified
//! dense product, decimate, view and export. The WebView passes only ids;
//! every output is staged in a fresh directory and published by rename.
use crate::{host::Host, photo_workspace, Reply};
use ovg_processing::photogrammetry::{
    mesh_decimate,
    model3d::{self, Receipt, Request, Source, Stage},
    model_export, model_texture,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use tauri::{Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

const MODELS: &str = "photogrammetry-models";
const MAX_MODELS: usize = 4;
const MAX_HOLE_CELLS: usize = 4096;
/// Peak working set of one job (decimation of 4M faces or an 8192 px atlas).
const WORK_BYTES: u64 = 3 << 30;

struct Job {
    handle: Uuid,
    id: Uuid,
    cancel: AtomicBool,
    stage: AtomicU64,
    completed: AtomicU64,
    total: AtomicU64,
}
static ACTIVE: OnceLock<Mutex<Option<Arc<Job>>>> = OnceLock::new();
fn active() -> &'static Mutex<Option<Arc<Job>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}
struct Guard(Arc<Job>);
impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut s) = active().lock() {
            if s.as_ref().is_some_and(|v| Arc::ptr_eq(v, &self.0)) {
                *s = None;
            }
        }
    }
}
// shortcut: own slot; a model job refuses to start beside a photo_workspace job, but those jobs do not check this slot (the UI blocks them), share one slot if the host ever runs them headless.
fn acquire(handle: Uuid, id: Uuid) -> Result<Guard, &'static str> {
    let mut s = active().lock().map_err(|_| "SESSION_FAILED")?;
    if s.is_some() || photo_workspace::job_running() {
        return Err("PHOTO_JOB_BUSY");
    }
    let job = Arc::new(Job {
        handle,
        id,
        cancel: AtomicBool::new(false),
        stage: AtomicU64::new(0),
        completed: AtomicU64::new(0),
        total: AtomicU64::new(0),
    });
    *s = Some(job.clone());
    Ok(Guard(job))
}
fn report(job: &Job, stage: Stage, completed: u64, total: u64) {
    let stage = match stage {
        Stage::Mesh => 1,
        Stage::Texture => 2,
        Stage::Export => 3,
        Stage::Tiles => 4,
    };
    job.stage.store(stage, Ordering::Release);
    job.completed.store(completed, Ordering::Release);
    job.total.store(total, Ordering::Release);
}
fn code(e: model3d::Error) -> &'static str {
    use model3d::Error as E;
    match e {
        E::Cancelled => "CANCELLED",
        E::Empty => "PHOTO_MODEL_EMPTY_SURFACE",
        E::Io(_) => "STORAGE_UNAVAILABLE",
        E::Texture(model_texture::Error::Source) => "PHOTO_MODEL_IMAGE_INVALID",
        E::Limit
        | E::Texture(model_texture::Error::Limit)
        | E::Decimate(mesh_decimate::Error::Limit)
        | E::Export(model_export::Error::Limit) => "RESOURCE_LIMIT",
        e => {
            eprintln!("photo model failed: {e:?}");
            "PHOTO_MODEL_FAILED"
        }
    }
}
/// Published model ids; only model folders count. With `sweep` the caller
/// holds the job slot, so `.model-*` staging and `.delete-*` trash belong to
/// no running job: a crash or a failed delete left them, and they are removed.
fn uuid_entries(base: &Path, sweep: bool) -> Result<Vec<Uuid>, &'static str> {
    let mut out = Vec::new();
    for e in fs::read_dir(base).map_err(|_| "STORAGE_UNAVAILABLE")? {
        let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        if let Ok(id) = Uuid::parse_str(&name) {
            if out.len() >= 32 {
                return Err("PHOTO_MODEL_LIMIT");
            }
            out.push(id);
        } else if sweep && (name.starts_with(".model-") || name.starts_with(".delete-")) {
            // Best effort: a folder still locked is retried by the next job.
            let _ = fs::remove_dir_all(e.path());
        }
    }
    Ok(out)
}
/// Models folder with room for one more model; the caller holds the job slot.
fn room(project: &Path) -> Result<PathBuf, &'static str> {
    let base = project.join(MODELS);
    fs::create_dir_all(&base).map_err(|_| "STORAGE_UNAVAILABLE")?;
    if !fs::symlink_metadata(&base)
        .map_err(|_| "STORAGE_UNAVAILABLE")?
        .file_type()
        .is_dir()
    {
        return Err("INVALID_PHOTO_ROOT");
    }
    if uuid_entries(&base, true)?.len() >= MAX_MODELS {
        return Err("PHOTO_MODEL_LIMIT");
    }
    Ok(base)
}
fn open_model(project: &Path, id: Uuid) -> Result<(PathBuf, Receipt), &'static str> {
    let base = project.join(MODELS);
    let dir = base.join(id.to_string());
    for p in [&base, &dir] {
        if !fs::symlink_metadata(p)
            .map_err(|_| "INVALID_PHOTO_MODEL")?
            .file_type()
            .is_dir()
        {
            return Err("INVALID_PHOTO_MODEL");
        }
    }
    let r = model3d::open(&dir, id).map_err(|_| "INVALID_PHOTO_MODEL")?;
    Ok((dir, r))
}
/// Fresh staging directory beside the published models; renamed only on success.
fn publish(
    project: &Path,
    id: Uuid,
    stop: &dyn Fn() -> bool,
    make: impl FnOnce(&Path) -> Result<Receipt, model3d::Error>,
) -> Result<Receipt, &'static str> {
    let base = room(project)?;
    let dest = base.join(id.to_string());
    if dest.exists() {
        return Err("PHOTO_JOB_EXISTS");
    }
    let stage = tempfile::Builder::new()
        .prefix(".model-")
        .tempdir_in(&base)
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    let r = make(stage.path()).map_err(code)?;
    if stop() {
        return Err("CANCELLED");
    }
    if dest.exists() {
        return Err("PHOTO_JOB_EXISTS");
    }
    fs::rename(stage.path(), &dest).map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok(r)
}

#[derive(Serialize)]
pub struct ModelProgress {
    pub stage: u64,
    pub completed: u64,
    pub total: u64,
}
#[tauri::command]
pub fn desktop_photo_model_status(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
) -> Reply<Option<ModelProgress>> {
    crate::trusted(&window)?;
    host.generation(handle).map_err(str::to_owned)?;
    let s = active().lock().map_err(|_| "SESSION_FAILED".to_owned())?;
    Ok(s.as_ref()
        .filter(|v| v.handle == handle && v.id == id)
        .map(|v| ModelProgress {
            stage: v.stage.load(Ordering::Acquire),
            completed: v.completed.load(Ordering::Acquire),
            total: v.total.load(Ordering::Acquire),
        }))
}
#[tauri::command]
pub fn desktop_photo_model_cancel(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
) -> Reply<()> {
    crate::trusted(&window)?;
    host.generation(handle).map_err(str::to_owned)?;
    let s = active().lock().map_err(|_| "SESSION_FAILED".to_owned())?;
    if let Some(v) = s.as_ref().filter(|v| v.handle == handle && v.id == id) {
        v.cancel.store(true, Ordering::Release);
    }
    Ok(())
}
#[tauri::command]
pub async fn desktop_photo_model_build(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    product_id: Uuid,
    faces: u32,
    atlas: u32,
) -> Reply<Receipt> {
    crate::run(window, host.inner().clone(), move |h| {
        let faces = faces as usize;
        if !matches!(atlas, 4096 | 8192)
            || !(model3d::MIN_FACES..=model3d::MAX_FACES).contains(&faces)
        {
            return Err("INVALID_MODEL_REQUEST");
        }
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id)?;
        let job = &guard.0;
        let stop = || job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
        // Refuse a full library before hashing the DSM and qualifying GCPs.
        room(&project)?;
        let src = photo_workspace::model_source(&project, product_id, &job.cancel)?;
        if stop() {
            return Err("CANCELLED");
        }
        let req = Request {
            job_id: id,
            product_id,
            target_faces: faces,
            atlas_side: atlas,
            max_hole_cells: MAX_HOLE_CELLS,
            max_work_bytes: WORK_BYTES,
        };
        let source = Source {
            grid: src.grid,
            z: &src.z,
            epsg: src.epsg,
            vertical_datum: &src.vertical_datum,
            views: &src.views,
            images: &src.images,
        };
        publish(&project, id, &stop, |dir| {
            model3d::build(&source, &req, dir, stop, |s, d, t| report(job, s, d, t))
        })
    })
    .await
}
/// New model version with fewer faces; the source model stays unchanged.
#[tauri::command]
pub async fn desktop_photo_model_decimate(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    model_id: Uuid,
    faces: u32,
) -> Reply<Receipt> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id)?;
        let job = &guard.0;
        let stop = || job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
        let (dir, r) = open_model(&project, model_id)?;
        let faces = faces as usize;
        if faces < model3d::MIN_FACES || faces >= r.triangles {
            return Err("INVALID_MODEL_REQUEST");
        }
        publish(&project, id, &stop, |out| {
            model3d::decimate_model(&dir, &r, id, faces, out, WORK_BYTES, stop, |s, d, t| {
                report(job, s, d, t)
            })
        })
    })
    .await
}
#[tauri::command]
pub async fn desktop_photo_models(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
) -> Reply<Vec<Receipt>> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let base = project.join(MODELS);
        match fs::symlink_metadata(&base) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Ok(m) if m.file_type().is_dir() => {}
            _ => return Err("INVALID_PHOTO_ROOT"),
        }
        let mut out = Vec::new();
        for id in uuid_entries(&base, false)? {
            // A damaged model is left out of the list rather than hiding the others.
            if let Ok((dir, r)) = open_model(&project, id) {
                // Nothing is written into a published folder, so its mtime is the build time.
                let built = fs::symlink_metadata(&dir)
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                out.push((built, r));
            }
        }
        // Oldest first, so the UI's "Mô hình {n}" labels stay put across builds.
        out.sort_by_key(|(t, r)| (*t, r.job_id));
        h.generation(handle)?;
        Ok(out.into_iter().map(|(_, r)| r).collect())
    })
    .await
}
#[tauri::command]
pub async fn desktop_photo_model_delete(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    model_id: Uuid,
) -> Reply<()> {
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        // Holding the slot keeps a running decimation or export off this model.
        let _guard = acquire(handle, model_id)?;
        let (dir, _) = open_model(&project, model_id)?;
        let trash = project.join(MODELS).join(format!(".delete-{model_id}"));
        fs::rename(&dir, &trash).map_err(|_| "STORAGE_UNAVAILABLE")?;
        fs::remove_dir_all(&trash).map_err(|_| "STORAGE_UNAVAILABLE")
    })
    .await
}
/// Header length (u32 LE), JSON {anchor, triangles, sha256}, then the
/// verified ENU viewer GLB of one published model.
#[tauri::command]
pub async fn desktop_photo_model_scene(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    model_id: Uuid,
) -> Reply<tauri::ipc::Response> {
    let bytes = crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let (dir, r) = open_model(&project, model_id)?;
        let (scene, glb) = model3d::scene(&dir, &r).map_err(|_| "PHOTO_MODEL_SCENE_UNAVAILABLE")?;
        let header = serde_json::to_vec(&scene).map_err(|_| "INVALID_PHOTO_MODEL")?;
        let mut out = Vec::with_capacity(4 + header.len() + glb.len());
        out.extend((header.len() as u32).to_le_bytes());
        out.extend(header);
        out.extend(glb);
        h.generation(handle)?;
        Ok(out)
    })
    .await?;
    Ok(tauri::ipc::Response::new(bytes))
}
/// Native folder picker; a fresh `OpenVietGIS-model-<id>` folder with every
/// listed artifact re-verified against the receipt. The private mesh stays.
#[tauri::command]
pub async fn desktop_photo_model_export(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    model_id: Uuid,
) -> Reply<Option<String>> {
    let app = window.app_handle().clone();
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id)?;
        let job = &guard.0;
        let stop = || job.cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
        let (dir, r) = open_model(&project, model_id)?;
        let Some(folder) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let parent = folder
            .into_path()
            .map_err(|_| "INVALID_EXPORT")?
            .canonicalize()
            .map_err(|_| "INVALID_EXPORT")?;
        let inside = project.canonicalize().map_err(|_| "INVALID_EXPORT")?;
        let dest = parent.join(format!("OpenVietGIS-model-{model_id}"));
        if parent.starts_with(&inside) {
            return Err("INVALID_EXPORT");
        }
        if dest.exists() {
            return Err("DESTINATION_EXISTS");
        }
        let stage = tempfile::Builder::new()
            .prefix(".photo-model-")
            .tempdir_in(&parent)
            .map_err(|_| "STORAGE_UNAVAILABLE")?;
        model3d::copy_package(&dir, &r, stage.path(), stop).map_err(code)?;
        if stop() {
            return Err("CANCELLED");
        }
        if dest.exists() {
            return Err("DESTINATION_EXISTS");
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_models_and_sweeps_leftovers_when_slot_is_held() {
        let base = tempfile::tempdir().unwrap();
        let ids: Vec<Uuid> = (1..=3).map(Uuid::from_u128).collect();
        for id in &ids {
            fs::create_dir(base.path().join(id.to_string())).unwrap();
        }
        // More leftovers than the 32-entry cap: crashed builds and failed deletes.
        for i in 0..40 {
            fs::create_dir_all(base.path().join(format!(".model-{i}/x"))).unwrap();
            fs::create_dir(base.path().join(format!(".delete-{}", Uuid::from_u128(i)))).unwrap();
        }
        assert_eq!(uuid_entries(base.path(), false).unwrap().len(), 3);
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 83);
        let mut kept = uuid_entries(base.path(), true).unwrap();
        kept.sort();
        assert_eq!(kept, ids);
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 3);
    }
}
