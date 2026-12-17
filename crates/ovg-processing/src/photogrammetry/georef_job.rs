//! SPEC 096 "Tối ưu camera" as a job without host state: reopen a sparse root by
//! its digest, run `georef::run` and publish `photogrammetry-optimized/<run>/`
//! through `run_store`. The host gives the job slot, the camera priors and the
//! EXIF sensors (from `georef_io`).
use super::{
    exif::Sensor,
    flight,
    geodesy::Height,
    georef::{self, CameraPrior, Gcp, Manifest, Settings},
    georef_io::{self, Geoid, GeoidInfo},
    run_store::{self, Sparse},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

/// One folder per run: model-text/, report.json, georef.json, request.json, receipt.json.
pub const RUNS: &str = "photogrammetry-optimized";
/// User geoid grids live in `<project>/photogrammetry-georef/geoid/<sha256>.gtx`.
const GEOID_ROOT: &str = "photogrammetry-georef";
const MAX_RUNS: usize = 32;
const GEOID_CAP: u64 = 256 << 20;
const RECEIPT_CAP: u64 = 16 << 20;
const MAX_WORK_BYTES: u64 = 3 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorSource {
    None,
    Metadata,
    Ppk,
}
/// GCP targets are in `settings.gcp_crs`; marks are on the undistorted model images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub settings: Settings,
    pub gcps: Vec<Gcp>,
    pub prior_source: PriorSource,
    /// Overrides the metadata height kind (DJI RTK ellipsoidal, else orthometric).
    pub metadata_height: Option<Height>,
    pub geoid_sha256: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub job_id: Uuid,
    pub sparse_id: Uuid,
    pub model_sha256: String,
    pub prior_source: PriorSource,
    pub priors: usize,
    /// SHA-256 of `georef.json`; binds products and reports to this run.
    pub georef_sha256: String,
    pub report: georef::Report,
}
/// A geoid grid copied into the project, found again by its SHA-256.
pub fn load_geoid(project: &Path, sha: &str) -> Result<Geoid, &'static str> {
    if !super::digest(sha) {
        return Err("GEOREF_INVALID_INPUT");
    }
    let path = project
        .join(GEOID_ROOT)
        .join("geoid")
        .join(format!("{sha}.gtx"));
    let b = georef_io::read_file(&path, GEOID_CAP, false).map_err(|_| "GEOREF_GEOID_MISSING")?;
    let g = Geoid::parse(&b).map_err(georef_io::Error::code)?;
    if g.sha256 != sha {
        return Err("GEOREF_GEOID_MISSING");
    }
    Ok(g)
}
/// Copy a user-picked GTX grid into the project by content hash; never bundled.
pub fn save_geoid(project: &Path, bytes: &[u8]) -> Result<GeoidInfo, &'static str> {
    if bytes.len() as u64 > GEOID_CAP {
        return Err("RESOURCE_LIMIT");
    }
    let g = Geoid::parse(bytes).map_err(georef_io::Error::code)?;
    let dir = run_store::kind_dir(&run_store::kind_dir(project, GEOID_ROOT)?, "geoid")?;
    let path = dir.join(format!("{}.gtx", g.sha256));
    // Re-checked, not just present: a copy cut short (disk full) is replaced, and the
    // grid only reaches its final name whole.
    if load_geoid(project, &g.sha256).is_err() {
        let part = dir.join(format!("{}.part", g.sha256));
        let _ = fs::remove_file(&part);
        run_store::write_new(&part, bytes)
            .and_then(|()| fs::rename(&part, &path).map_err(|_| "STORAGE_UNAVAILABLE"))
            .inspect_err(|_| {
                let _ = fs::remove_file(&part);
            })?;
    }
    Ok(g.info())
}
fn json<T: Serialize>(v: &T) -> Result<Vec<u8>, &'static str> {
    serde_json::to_vec_pretty(v).map_err(|_| "GEOREF_INVALID_INPUT")
}
/// Run "Tối ưu camera" as job `id` and publish it. On any error or cancel no run
/// folder is left, and the sparse root is only read.
pub fn optimize(
    project: &Path,
    id: Uuid,
    sparse: Sparse<'_>,
    request: &Request,
    priors: &[CameraPrior],
    sensors: &HashMap<String, Sensor>,
    cancel: &AtomicBool,
) -> Result<Receipt, &'static str> {
    let stop = || cancel.load(Ordering::Acquire);
    optimize_with(project, id, sparse, request, priors, sensors, cancel, stop)
}
#[allow(clippy::too_many_arguments)]
fn optimize_with(
    project: &Path,
    id: Uuid,
    sparse: Sparse<'_>,
    request: &Request,
    priors: &[CameraPrior],
    sensors: &HashMap<String, Sensor>,
    cancel: &AtomicBool,
    stop: impl Fn() -> bool + Copy,
) -> Result<Receipt, &'static str> {
    if request.gcps.len() > 1024 || request.gcps.iter().any(|g| g.marks.len() > 256) {
        return Err("RESOURCE_LIMIT");
    }
    let stage = run_store::stage(project, RUNS, id, MAX_RUNS, "PHOTO_OPTIMIZE_LIMIT")?;
    let model = flight::reopen_model(sparse.root, sparse.model_sha256, sparse.registered, cancel)
        .map_err(|_| {
        if stop() {
            "CANCELLED"
        } else {
            "PHOTO_MODEL_REOPEN_FAILED"
        }
    })?;
    let geoid = request
        .geoid_sha256
        .as_deref()
        .map(|s| load_geoid(project, s))
        .transpose()?;
    let tracks = georef_io::load_tracks(sparse.root, &model.views, request.settings.max_points)
        .map_err(georef_io::Error::code)?;
    let grid = geoid.as_ref().map(Geoid::grid);
    let out = georef::run(
        &model.views,
        &tracks,
        &request.gcps,
        priors,
        sensors,
        &request.settings,
        grid.as_ref()
            .zip(geoid.as_ref())
            .map(|(g, s)| (g, s.sha256.as_str())),
        MAX_WORK_BYTES,
        stop,
    )
    .map_err(georef::Error::code)?;
    let text = stage.path().join("model-text");
    fs::create_dir(&text).map_err(|_| "STORAGE_UNAVAILABLE")?;
    for (name, body) in [
        ("cameras.txt", &out.cameras_txt),
        ("images.txt", &out.images_txt),
        ("points3D.txt", &out.points_txt),
    ] {
        run_store::write_new(&text.join(name), body.as_bytes())?;
    }
    let manifest = json(&out.report.manifest())?;
    run_store::write_new(&stage.path().join("report.json"), &json(&out.report)?)?;
    run_store::write_new(&stage.path().join("georef.json"), &manifest)?;
    run_store::write_new(&stage.path().join("request.json"), &json(request)?)?;
    let receipt = Receipt {
        job_id: id,
        sparse_id: sparse.id,
        model_sha256: sparse.model_sha256.to_owned(),
        prior_source: request.prior_source,
        priors: priors.len(),
        georef_sha256: georef_io::sha256(&manifest),
        report: out.report,
    };
    if stop() {
        return Err("CANCELLED");
    }
    stage.publish(&receipt)?;
    Ok(receipt)
}
/// Completed runs, by id.
pub fn list(project: &Path) -> Result<Vec<Receipt>, &'static str> {
    run_store::list(project, RUNS, RECEIPT_CAP)
}
/// Reopen a completed run with the request it ran with. Its `georef.json` must be
/// the receipt's manifest with the recorded SHA-256.
pub fn completed(project: &Path, id: Uuid) -> Result<(Receipt, Request), &'static str> {
    let q: Receipt = run_store::receipt(project, RUNS, id, RECEIPT_CAP)?;
    let dir = run_store::run_dir(project, RUNS, id)?;
    let r: Request = run_store::read_json(&dir.join("request.json"), RECEIPT_CAP)?;
    let manifest = georef_io::read_file(&dir.join("georef.json"), 1 << 20, false)
        .map_err(|_| "INVALID_PHOTO_RECEIPT")?;
    // Compared as parsed values: both sides come from the same JSON digits.
    let parsed: Option<Manifest> = serde_json::from_slice(&manifest).ok();
    if georef_io::sha256(&manifest) != q.georef_sha256
        || parsed != Some(q.report.manifest())
        || r.settings.gcp_crs != q.report.gcp_crs
        || r.settings.output_crs != q.report.output_crs
    {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok((q, r))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::super::georef::tests::{colmap_case, settings};
    use super::*;
    use std::{cell::Cell, path::PathBuf};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Temp {
        let p = std::env::temp_dir().join(format!("ovg-georef-job-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
    /// Every file below `dir` with its bytes.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }
    /// The synthetic EPSG:5897 block as a sparse root in the `flight::reopen_model`
    /// layout. Its model text is the block solved once, standing in for "Căn ảnh".
    pub(crate) fn sparse_root(root: &Path) -> (String, usize, Vec<Gcp>) {
        let (views, tracks, gcps, _, _) = colmap_case(5);
        let s = settings();
        let out = georef::run(
            &views,
            &tracks,
            &gcps,
            &[],
            &HashMap::new(),
            &s,
            None,
            1 << 30,
            || false,
        )
        .unwrap();
        for d in ["model-text", "sparse/0", "dense/images", "dense/sparse"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        for (n, b) in [
            ("cameras.txt", &out.cameras_txt),
            ("images.txt", &out.images_txt),
            ("points3D.txt", &out.points_txt),
        ] {
            fs::write(root.join("model-text").join(n), b).unwrap();
        }
        for n in ["cameras.bin", "images.bin", "points3D.bin"] {
            fs::write(root.join("dense/sparse").join(n), n).unwrap();
            fs::write(root.join("sparse/0").join(n), n).unwrap();
        }
        let views =
            super::super::colmap_model::parse(&out.cameras_txt, &out.images_txt, 4096).unwrap();
        for v in &views {
            fs::write(root.join("dense/images").join(&v.name), &v.name).unwrap();
        }
        let sha = flight::model_digest(root, &views, &AtomicBool::new(false)).unwrap();
        (sha, views.len(), gcps)
    }
    pub(crate) fn request(gcps: Vec<Gcp>) -> Request {
        Request {
            settings: settings(),
            gcps,
            prior_source: PriorSource::None,
            metadata_height: None,
            geoid_sha256: None,
        }
    }
    #[test]
    fn optimize_publishes_a_run_that_reopens_with_its_checks() {
        let t = temp("ok");
        let (project, root) = (t.0.join("project"), t.0.join("project/sparse"));
        fs::create_dir_all(&root).unwrap();
        let (sha, registered, gcps) = sparse_root(&root);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered,
        };
        let req = request(gcps);
        let before = snapshot(&root);
        let (id, cancel) = (Uuid::new_v4(), AtomicBool::new(false));
        let q = optimize(&project, id, sparse, &req, &[], &HashMap::new(), &cancel).unwrap();
        assert_eq!(snapshot(&root), before);
        let c = q.report.check;
        assert!(
            c.count >= 3 && c.rmse_xy_m <= 0.045 && c.rmse_m[2] <= 0.045,
            "{c:?}"
        );
        let run = project.join(RUNS).join(id.to_string());
        for f in [
            "model-text/cameras.txt",
            "model-text/images.txt",
            "model-text/points3D.txt",
            "report.json",
            "request.json",
            "receipt.json",
        ] {
            assert!(run.join(f).is_file(), "{f}");
        }
        let manifest = fs::read(run.join("georef.json")).unwrap();
        assert_eq!(georef_io::sha256(&manifest), q.georef_sha256);
        let (back, r) = completed(&project, id).unwrap();
        assert_eq!(
            (back.job_id, back.sparse_id, back.model_sha256.as_str()),
            (id, sparse.id, sha.as_str())
        );
        // JSON text keeps f64 to within an ulp, so compare with the request as written.
        let written: Request = serde_json::from_slice(&json(&req).unwrap()).unwrap();
        assert_eq!((back.georef_sha256, r), (q.georef_sha256.clone(), written));
        assert_eq!(list(&project).unwrap().len(), 1);
        assert_eq!(
            optimize(&project, id, sparse, &req, &[], &HashMap::new(), &cancel).err(),
            Some("PHOTO_JOB_EXISTS")
        );
        // A changed model refuses to reopen; a changed georef.json is not this run.
        let other = Sparse {
            model_sha256: &q.georef_sha256,
            ..sparse
        };
        assert_eq!(
            optimize(
                &project,
                Uuid::new_v4(),
                other,
                &req,
                &[],
                &HashMap::new(),
                &cancel
            )
            .err(),
            Some("PHOTO_MODEL_REOPEN_FAILED")
        );
        fs::write(run.join("georef.json"), b"{}").unwrap();
        assert_eq!(completed(&project, id).err(), Some("INVALID_PHOTO_RECEIPT"));
    }
    #[test]
    fn cancel_and_refusals_leave_no_run_and_the_sparse_root_unchanged() {
        let t = temp("refuse");
        let (project, root) = (t.0.join("project"), t.0.join("project/sparse"));
        fs::create_dir_all(&root).unwrap();
        let (sha, registered, gcps) = sparse_root(&root);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered,
        };
        let before = snapshot(&root);
        let cancel = AtomicBool::new(false);
        // Cancelled from the fourth check on, inside the adjustment of `georef::run`.
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        let req = request(gcps.clone());
        let r = optimize_with(
            &project,
            Uuid::new_v4(),
            sparse,
            &req,
            &[],
            &HashMap::new(),
            &cancel,
            stop,
        );
        assert_eq!(r.err(), Some("CANCELLED"));
        assert!(calls.get() > 3);
        let mut bad = gcps.clone();
        bad[0].sigma_xy_m = 0.;
        let r = optimize(
            &project,
            Uuid::new_v4(),
            sparse,
            &request(bad),
            &[],
            &HashMap::new(),
            &cancel,
        );
        assert_eq!(r.err(), Some("GEOREF_INVALID_INPUT"));
        let mut missing = request(gcps);
        missing.geoid_sha256 = Some("a".repeat(64));
        let r = optimize(
            &project,
            Uuid::new_v4(),
            sparse,
            &missing,
            &[],
            &HashMap::new(),
            &cancel,
        );
        assert_eq!(r.err(), Some("GEOREF_GEOID_MISSING"));
        assert!(fs::read_dir(project.join(RUNS)).unwrap().next().is_none());
        assert_eq!(snapshot(&root), before);
        assert!(list(&project).unwrap().is_empty());
    }
    #[test]
    fn geoid_is_copied_by_hash_and_found_again() {
        let t = temp("geoid");
        let mut b = Vec::new();
        [20.5f64, 105.5, 0.5, 0.5]
            .iter()
            .for_each(|v| b.extend(v.to_be_bytes()));
        b.extend(3i32.to_be_bytes());
        b.extend(2i32.to_be_bytes());
        [-20f32, -21., -22., -23., -24., -25.]
            .iter()
            .for_each(|v| b.extend(v.to_be_bytes()));
        let info = save_geoid(&t.0, &b).unwrap();
        assert_eq!(save_geoid(&t.0, &b).unwrap(), info);
        assert_eq!(load_geoid(&t.0, &info.sha256).unwrap().sha256, info.sha256);
        assert_eq!(load_geoid(&t.0, "A").err(), Some("GEOREF_INVALID_INPUT"));
        assert_eq!(
            load_geoid(&t.0, &"0".repeat(64)).err(),
            Some("GEOREF_GEOID_MISSING")
        );
        assert!(save_geoid(&t.0, &b[..b.len() - 1]).is_err());

        // A copy cut short by a full disk is repaired by saving the grid again.
        let dir = t.0.join(GEOID_ROOT).join("geoid");
        fs::write(dir.join(format!("{}.gtx", info.sha256)), &b[..b.len() / 2]).unwrap();
        fs::write(dir.join(format!("{}.part", info.sha256)), b"stale").unwrap();
        assert!(load_geoid(&t.0, &info.sha256).is_err());
        assert_eq!(save_geoid(&t.0, &b).unwrap(), info);
        assert_eq!(load_geoid(&t.0, &info.sha256).unwrap().sha256, info.sha256);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}
