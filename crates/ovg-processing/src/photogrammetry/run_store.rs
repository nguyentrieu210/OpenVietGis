//! Private run folders of the photo jobs (SPEC 096–099) below a project:
//! `<project>/<kind>/<id>/`, written in `<kind>/.staging-<id>` with `receipt.json`
//! last and published by rename, so a listed run is always complete. Callers hold
//! the single photo job slot of their host.
use super::georef_io;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const RECEIPT: &str = "receipt.json";
const STAGING: &str = ".staging-";
/// Run folders read by `list`; more means a foreign or corrupt folder.
const MAX_LISTED: usize = 4096;

fn private_dir(p: &Path) -> Result<(), &'static str> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(p).map_err(|_| "STORAGE_UNAVAILABLE")
}
/// `<parent>/<name>`, created private on demand; a link or file there is refused.
pub fn kind_dir(parent: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let p = parent.join(name);
    match fs::symlink_metadata(&p) {
        Ok(m) if m.file_type().is_dir() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => private_dir(&p)?,
        _ => return Err("INVALID_PHOTO_ROOT"),
    }
    Ok(p)
}
/// Write a new file; an existing path is never replaced.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|_| "STORAGE_UNAVAILABLE")
}
/// The sparse root a job reads, as its trusted receipt records it.
#[derive(Debug, Clone, Copy)]
pub struct Sparse<'a> {
    pub root: &'a Path,
    pub id: Uuid,
    pub model_sha256: &'a str,
    pub registered: usize,
}
/// A run folder name is exactly the hyphenated id.
fn run_id(name: &OsStr) -> Option<Uuid> {
    let s = name.to_str()?;
    Uuid::parse_str(s).ok().filter(|u| u.to_string() == s)
}
/// A run being written. Dropped before `publish` (error or cancel), its folder is removed.
pub struct Stage {
    dir: PathBuf,
    dest: PathBuf,
}
impl Stage {
    pub fn path(&self) -> &Path {
        &self.dir
    }
    /// Write `receipt.json` last and publish the run by rename.
    pub fn publish(self, receipt: &impl Serialize) -> Result<PathBuf, &'static str> {
        let b = serde_json::to_vec_pretty(receipt).map_err(|_| "STORAGE_UNAVAILABLE")?;
        write_new(&self.dir.join(RECEIPT), &b)?;
        // rename(2) would replace an empty folder at the destination.
        if fs::symlink_metadata(&self.dest).is_ok() {
            return Err("PHOTO_JOB_EXISTS");
        }
        fs::rename(&self.dir, &self.dest).map_err(|_| "STORAGE_UNAVAILABLE")?;
        Ok(self.dest.clone())
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // Already gone after `publish`.
        let _ = fs::remove_dir_all(&self.dir);
    }
}
/// Stage run `id` of `kind`. Refuses a nil or existing id and a kind that already
/// holds `cap` completed runs (`full`). Staging folders left by a crashed run are
/// removed first.
pub fn stage(
    project: &Path,
    kind: &str,
    id: Uuid,
    cap: usize,
    full: &'static str,
) -> Result<Stage, &'static str> {
    if id.is_nil() {
        return Err("INVALID_PHOTO_JOB");
    }
    let root = kind_dir(project, kind)?;
    let dest = root.join(id.to_string());
    if fs::symlink_metadata(&dest).is_ok() {
        return Err("PHOTO_JOB_EXISTS");
    }
    let mut runs = 0;
    for e in fs::read_dir(&root).map_err(|_| "STORAGE_UNAVAILABLE")? {
        let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = e.file_name();
        if name.to_string_lossy().starts_with(STAGING) {
            // Best effort: one that cannot be removed now is still not counted.
            let _ = fs::remove_dir_all(e.path());
        } else if run_id(&name).is_some() {
            runs += 1;
        }
    }
    if runs >= cap {
        return Err(full);
    }
    let dir = root.join(format!("{STAGING}{id}"));
    private_dir(&dir)?;
    Ok(Stage { dir, dest })
}
/// A completed run folder; links are refused.
pub fn run_dir(project: &Path, kind: &str, id: Uuid) -> Result<PathBuf, &'static str> {
    let root = project.join(kind);
    let dir = root.join(id.to_string());
    for p in [&root, &dir] {
        let m = fs::symlink_metadata(p).map_err(|_| "INVALID_PHOTO_RECEIPT")?;
        if !m.file_type().is_dir() {
            return Err("INVALID_PHOTO_RECEIPT");
        }
    }
    Ok(dir)
}
/// A JSON file of at most `cap` bytes; links and oversized files are refused.
pub fn read_json<T: DeserializeOwned>(p: &Path, cap: u64) -> Result<T, &'static str> {
    let b = georef_io::read_file(p, cap, false).map_err(|_| "INVALID_PHOTO_RECEIPT")?;
    serde_json::from_slice(&b).map_err(|_| "INVALID_PHOTO_RECEIPT")
}
#[derive(Deserialize)]
struct JobId {
    job_id: Uuid,
}
/// The receipt of run `id`; it must name its own folder in `job_id`.
pub fn receipt<T: DeserializeOwned>(
    project: &Path,
    kind: &str,
    id: Uuid,
    cap: u64,
) -> Result<T, &'static str> {
    let path = run_dir(project, kind, id)?.join(RECEIPT);
    if read_json::<JobId>(&path, cap)?.job_id != id {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    read_json(&path, cap)
}
/// Receipts of the completed runs of `kind`, by id; no folder yet is no run.
pub fn list<T: DeserializeOwned>(
    project: &Path,
    kind: &str,
    cap: u64,
) -> Result<Vec<T>, &'static str> {
    let root = project.join(kind);
    match fs::symlink_metadata(&root) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(m) if m.file_type().is_dir() => {}
        _ => return Err("INVALID_PHOTO_ROOT"),
    }
    let mut ids = Vec::new();
    for e in fs::read_dir(&root).map_err(|_| "STORAGE_UNAVAILABLE")? {
        if let Some(id) = run_id(&e.map_err(|_| "STORAGE_UNAVAILABLE")?.file_name()) {
            ids.push(id);
        }
        if ids.len() > MAX_LISTED {
            return Err("INVALID_PHOTO_ROOT");
        }
    }
    ids.sort();
    ids.into_iter()
        .map(|id| receipt(project, kind, id, cap))
        .collect()
}
/// One rename takes run `id` out of the list; what a failed removal leaves is
/// staging that the next [`stage`] sweeps.
pub fn delete(project: &Path, kind: &str, id: Uuid) -> Result<(), &'static str> {
    let dir = run_dir(project, kind, id)?;
    let trash = project
        .join(kind)
        .join(format!("{STAGING}{}", Uuid::new_v4()));
    fs::rename(dir, &trash).map_err(|_| "STORAGE_UNAVAILABLE")?;
    let _ = fs::remove_dir_all(trash);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-run-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
    #[test]
    fn stage_publishes_by_rename_and_refuses_existing_full_or_dropped_runs() {
        let project = temp("publish");
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(list::<Value>(&project, "runs", 1024).unwrap().is_empty());
        let s = stage(&project, "runs", a, 2, "FULL").unwrap();
        assert!(s.path().ends_with(format!(".staging-{a}")));
        write_new(&s.path().join("out.txt"), b"x").unwrap();
        assert_eq!(
            write_new(&s.path().join("out.txt"), b"y"),
            Err("STORAGE_UNAVAILABLE")
        );
        let dir = s.publish(&json!({ "job_id": a, "n": 1 })).unwrap();
        assert_eq!(dir, project.join("runs").join(a.to_string()));
        assert_eq!(fs::read(dir.join("out.txt")).unwrap(), b"x");
        assert_eq!(names(&project.join("runs")), [a.to_string()]);
        let q: Value = receipt(&project, "runs", a, 1024).unwrap();
        assert_eq!(q["n"], 1);
        assert_eq!(
            stage(&project, "runs", a, 2, "FULL").err(),
            Some("PHOTO_JOB_EXISTS")
        );
        assert_eq!(
            stage(&project, "runs", Uuid::nil(), 2, "FULL").err(),
            Some("INVALID_PHOTO_JOB")
        );
        // A dropped stage (error or cancel) leaves nothing.
        let s = stage(&project, "runs", b, 2, "FULL").unwrap();
        write_new(&s.path().join("partial"), b"x").unwrap();
        drop(s);
        assert_eq!(names(&project.join("runs")), [a.to_string()]);
        // A crashed run's staging folder is swept and not counted; other entries stay.
        fs::create_dir_all(project.join("runs/.staging-old/model-text")).unwrap();
        fs::write(project.join("runs/notes.txt"), b"x").unwrap();
        let s = stage(&project, "runs", b, 2, "FULL").unwrap();
        assert!(!project.join("runs/.staging-old").exists());
        s.publish(&json!({ "job_id": b })).unwrap();
        assert_eq!(
            stage(&project, "runs", Uuid::new_v4(), 2, "FULL").err(),
            Some("FULL")
        );
        assert_eq!(list::<Value>(&project, "runs", 1024).unwrap().len(), 2);
        fs::remove_dir_all(&project).unwrap();
    }
    #[test]
    fn receipts_must_name_their_folder_and_links_are_refused() {
        let project = temp("receipt");
        let id = Uuid::new_v4();
        let s = stage(&project, "runs", id, 8, "FULL").unwrap();
        s.publish(&json!({ "job_id": Uuid::new_v4() })).unwrap();
        assert_eq!(
            receipt::<Value>(&project, "runs", id, 1024).err(),
            Some("INVALID_PHOTO_RECEIPT")
        );
        assert_eq!(
            list::<Value>(&project, "runs", 1024).err(),
            Some("INVALID_PHOTO_RECEIPT")
        );
        let path = project.join("runs").join(id.to_string()).join(RECEIPT);
        fs::write(&path, json!({ "job_id": id }).to_string()).unwrap();
        assert!(receipt::<Value>(&project, "runs", id, 1024).is_ok());
        assert_eq!(
            receipt::<Value>(&project, "runs", id, 4).err(),
            Some("INVALID_PHOTO_RECEIPT")
        );
        assert_eq!(
            run_dir(&project, "runs", Uuid::new_v4()).err(),
            Some("INVALID_PHOTO_RECEIPT")
        );
        #[cfg(unix)]
        {
            let real = project.join("real.json");
            fs::rename(&path, &real).unwrap();
            std::os::unix::fs::symlink(&real, &path).unwrap();
            assert_eq!(
                receipt::<Value>(&project, "runs", id, 1024).err(),
                Some("INVALID_PHOTO_RECEIPT")
            );
            std::os::unix::fs::symlink(project.join("runs"), project.join("linked")).unwrap();
            assert_eq!(
                stage(&project, "linked", Uuid::new_v4(), 8, "FULL").err(),
                Some("INVALID_PHOTO_ROOT")
            );
        }
        fs::write(project.join("file"), b"x").unwrap();
        assert_eq!(
            stage(&project, "file", Uuid::new_v4(), 8, "FULL").err(),
            Some("INVALID_PHOTO_ROOT")
        );
        assert_eq!(
            list::<Value>(&project, "file", 1024).err(),
            Some("INVALID_PHOTO_ROOT")
        );
        fs::remove_dir_all(&project).unwrap();
    }
}
