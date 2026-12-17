//! SPEC 097 products run: `products::build` on a stored GCP alignment
//! (`alignment_job`), staged and published through `run_store` as
//! `photogrammetry-products/<id>/` (`receipt.json` and `products/`), with delete
//! and a verified copy for "Xuất thư mục".
use super::{
    alignment_job,
    model_export::{safe_path, Artifact, Out},
    ortho::Grid,
    products::{self, Georef, Manifest, Options},
    run_store::{self, Sparse},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub const RUNS: &str = "photogrammetry-products";
const MAX_RUNS: usize = 8;
const CAP: u64 = 4 << 20;
const DIR: &str = "products";
const MANIFEST: &str = "products.json";

/// The dense cloud the products are made from: COLMAP fused-PLY schema in the
/// sparse-root frame, as the host wrote it.
#[derive(Clone, Copy)]
pub struct Dense<'a> {
    pub cloud: &'a Path,
    pub sha256: &'a str,
    pub bytes: u64,
    pub points: u64,
    /// Area of interest in the alignment CRS.
    pub grid: Grid,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub job_id: Uuid,
    pub sparse_id: Uuid,
    pub alignment_id: Uuid,
    pub model_sha256: String,
    pub cloud_sha256: String,
    pub manifest: Manifest,
    /// Every file under `products/`, `products.json` and the Shapefile parts included.
    pub files: Vec<Artifact>,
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
pub(super) fn artifact(dir: &Path, name: &str) -> Result<Artifact, &'static str> {
    let mut h = Sha256::new();
    let f = File::open(dir.join(name)).map_err(|_| "INVALID_PHOTO_RECEIPT")?;
    let bytes = std::io::copy(&mut f.take(64 << 30), &mut h).map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok(Artifact {
        path: name.to_owned(),
        bytes,
        sha256: format!("{:x}", h.finalize()),
    })
}
/// Build products run `id` from the dense cloud and alignment `alignment_id` of
/// `sparse`. Every refusal or failure leaves no run folder.
#[allow(clippy::too_many_arguments)]
pub fn build(
    project: &Path,
    id: Uuid,
    sparse: Sparse<'_>,
    alignment_id: Uuid,
    dense: &Dense<'_>,
    options: Options,
    cancel: &AtomicBool,
    progress: impl FnMut(products::Stage, u64, u64),
) -> Result<Receipt, &'static str> {
    if options.laz && !options.las {
        return Err("INVALID_PRODUCT_OPTIONS");
    }
    let (a, aligned) = alignment_job::reopen(project, alignment_id, sparse.root, cancel)?;
    if a.sparse_id != sparse.id
        || a.model_sha256 != sparse.model_sha256
        || a.registered != sparse.registered
    {
        return Err("PHOTO_MODEL_MISMATCH");
    }
    let stage = run_store::stage(project, RUNS, id, MAX_RUNS, "PHOTO_RECONSTRUCTION_LIMIT")?;
    let (out, scratch) = (stage.path().join(DIR), stage.path().join("scratch"));
    for d in [&out, &scratch] {
        fs::create_dir(d).map_err(|_| "STORAGE_UNAVAILABLE")?;
    }
    let request = products::Request {
        georef: Georef::Gcp(&aligned),
        model_root: sparse.root,
        registered: sparse.registered,
        cloud: dense.cloud,
        cloud_sha256: dense.sha256,
        cloud_bytes: dense.bytes,
        points: dense.points,
        extent: dense.grid,
        options,
        out: &out,
        scratch: &scratch,
        // shortcut: fixed budgets, free RAM and disk are not probed; an I/O error aborts and the staging is removed.
        memory_bytes: 1 << 30,
        disk_bytes: 256 << 30,
    };
    let stopped = || cancel.load(Ordering::Acquire);
    let manifest = products::build(&request, cancel, progress).map_err(|e| {
        if stopped() {
            "CANCELLED"
        } else {
            code(e)
        }
    })?;
    fs::remove_dir_all(&scratch).map_err(|_| "STORAGE_UNAVAILABLE")?;
    let mut files = Vec::new();
    for e in fs::read_dir(&out).map_err(|_| "STORAGE_UNAVAILABLE")? {
        let e = e.map_err(|_| "STORAGE_UNAVAILABLE")?;
        let name = e
            .file_name()
            .into_string()
            .map_err(|_| "INVALID_PHOTO_ROOT")?;
        if !e.file_type().is_ok_and(|t| t.is_file()) || !safe_path(&name) || files.len() == 64 {
            return Err("INVALID_PHOTO_ROOT");
        }
        // Listed products were hashed by their read-back; hash the rest.
        files.push(match manifest.products.iter().find(|p| p.file == name) {
            Some(p) => Artifact {
                path: name,
                bytes: p.bytes,
                sha256: p.sha256.clone(),
            },
            None => artifact(&out, &name)?,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let r = Receipt {
        job_id: id,
        sparse_id: sparse.id,
        alignment_id,
        model_sha256: sparse.model_sha256.to_owned(),
        cloud_sha256: dense.sha256.to_owned(),
        manifest,
        files,
    };
    if stopped() {
        return Err("CANCELLED");
    }
    stage.publish(&r)?;
    Ok(r)
}
/// Completed runs, by id.
pub fn list(project: &Path) -> Result<Vec<Receipt>, &'static str> {
    run_store::list(project, RUNS, CAP)
}
/// Completed run `id`: its `products/` folder and receipt, `products.json` checked.
pub fn open(project: &Path, id: Uuid) -> Result<(PathBuf, Receipt), &'static str> {
    let r: Receipt = run_store::receipt(project, RUNS, id, CAP)?;
    let dir = run_store::run_dir(project, RUNS, id)?.join(DIR);
    let b = run_store::read_json::<Manifest>(&dir.join(MANIFEST), CAP)?;
    let listed = r.files.iter().find(|a| a.path == MANIFEST);
    // `copy` and its cleanup join these names onto the export folder: one plain file name each.
    if r.files
        .iter()
        .any(|a| !safe_path(&a.path) || a.path.contains('/'))
        || b != r.manifest
        || listed != Some(&artifact(&dir, MANIFEST)?)
    {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok((dir, r))
}
/// Remove run `id`, so the user can get below the 8-run limit.
pub fn delete(project: &Path, id: Uuid) -> Result<(), &'static str> {
    open(project, id)?;
    run_store::delete(project, RUNS, id)
}
/// "Xuất thư mục": copy every file of run `id` into `to`, an empty folder outside
/// the project, and check each copy against the receipt. A failed copy removes
/// what it wrote.
pub fn copy(project: &Path, id: Uuid, to: &Path, cancel: &AtomicBool) -> Result<(), &'static str> {
    let (dir, r) = open(project, id)?;
    let empty = fs::symlink_metadata(to).is_ok_and(|m| m.is_dir())
        && fs::read_dir(to).is_ok_and(|mut d| d.next().is_none());
    let inside = match (to.canonicalize(), project.canonicalize()) {
        (Ok(t), Ok(p)) => t.starts_with(p),
        _ => true,
    };
    if !empty || inside {
        return Err("INVALID_EXPORT");
    }
    copy_files(&dir, &r, to, cancel).inspect_err(|_| {
        // `open` allowed only plain names and `to` was empty: this removes our copies only.
        for a in &r.files {
            let _ = fs::remove_file(to.join(&a.path));
        }
    })
}
fn copy_files(dir: &Path, r: &Receipt, to: &Path, cancel: &AtomicBool) -> Result<(), &'static str> {
    let mut out = Out::new(to);
    for a in &r.files {
        if cancel.load(Ordering::Acquire) {
            return Err("CANCELLED");
        }
        let mut f = File::open(dir.join(&a.path)).map_err(|_| "INVALID_PHOTO_RECEIPT")?;
        out.stream(&a.path, |w| {
            std::io::copy(&mut (&mut f).take(a.bytes + 1), w)?;
            Ok(())
        })
        .map_err(|_| "STORAGE_UNAVAILABLE")?;
    }
    if out.files != r.files {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::{alignment_job::tests::fixture_with, flight};
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-products-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    const GRID: Grid = Grid {
        origin_x: 500000.,
        origin_y: 1200000.,
        gsd: 0.5,
        width: 12,
        height: 12,
    };
    const OPTIONS: Options = Options {
        dsm_gsd: 0.5,
        ortho_gsd: Some(0.5),
        dtm: true,
        contour_interval_m: Some(0.5),
        las: true,
        ply: true,
        laz: true,
    };
    /// Cameras 20 m above the patch, looking down.
    pub(crate) fn down(p: [f64; 3]) -> [f64; 3] {
        [500000. + 2. * p[0], 1200000. - 2. * p[1], 100. - 2. * p[2]]
    }
    /// Every product of the patch cloud on alignment `aid`, as run `id`.
    pub(crate) fn products(project: &Path, id: Uuid, sparse: Sparse<'_>, aid: Uuid) -> Receipt {
        let path = project.join("fused.ply");
        let (points, bytes, sha256) = cloud(&path);
        let dense = Dense {
            cloud: &path,
            sha256: &sha256,
            bytes,
            points,
            grid: GRID,
        };
        let cancel = AtomicBool::new(false);
        build(
            project,
            id,
            sparse,
            aid,
            &dense,
            OPTIONS,
            &cancel,
            |_, _, _| {},
        )
        .unwrap()
    }
    /// 3600 points on a 3 × 3 model-unit patch seen by both views, sloping in x;
    /// returns the points, bytes and SHA-256.
    fn cloud(path: &Path) -> (u64, u64, String) {
        let mut b = b"ply\nformat binary_little_endian 1.0\nelement vertex 3600\n".to_vec();
        for p in ["x", "y", "z", "nx", "ny", "nz"] {
            b.extend(format!("property float {p}\n").bytes());
        }
        for p in ["red", "green", "blue"] {
            b.extend(format!("property uchar {p}\n").bytes());
        }
        b.extend(b"end_header\n");
        for i in 0..60 {
            for j in 0..60 {
                let (x, y) = (0.025 + 0.05 * f64::from(i), 0.025 + 0.05 * f64::from(j));
                for v in [x, y, 10. - 0.25 * x, 0., 0., -1.] {
                    b.extend((v as f32).to_le_bytes());
                }
                b.extend([200, 120, 40]);
            }
        }
        fs::write(path, b).unwrap();
        let bytes = fs::metadata(path).unwrap().len();
        let sha = flight::cloud_fingerprint(path, bytes, &AtomicBool::new(false)).unwrap();
        (3600, bytes, sha)
    }
    #[test]
    fn builds_a_verified_run_that_copies_and_deletes() {
        let project = temp("run");
        let root = project.join("sparse");
        let (sha, q) = fixture_with(&root, down);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered: 2,
        };
        let (aid, cancel) = (Uuid::new_v4(), AtomicBool::new(false));
        alignment_job::publish(&project, aid, sparse, &q, &cancel).unwrap();
        let id = Uuid::new_v4();
        let r = products(&project, id, sparse, aid);
        let path = project.join("fused.ply");
        let (points, bytes, cloud_sha) = cloud(&path);
        assert_eq!(cloud_sha, r.cloud_sha256);
        let dense = Dense {
            cloud: &path,
            sha256: &cloud_sha,
            bytes,
            points,
            grid: GRID,
        };
        let options = OPTIONS;
        let none = |_: products::Stage, _: u64, _: u64| {};
        let run = |id, o, d: &Dense<'_>| build(&project, id, sparse, aid, d, o, &cancel, none);
        let names: Vec<&str> = r.files.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(
            names,
            [
                "Contours.cpg",
                "Contours.dbf",
                "Contours.geojson",
                "Contours.prj",
                "Contours.shp",
                "Contours.shx",
                "DSM.tif",
                "DTM.tif",
                "DenseCloud.las",
                "DenseCloud.laz",
                "DenseCloud.ply",
                "Orthomosaic.tif",
                "products.json"
            ]
        );
        let (dir, back) = open(&project, id).unwrap();
        let json = serde_json::to_vec(&r).unwrap();
        assert_eq!(back, serde_json::from_slice::<Receipt>(&json).unwrap());
        assert_eq!(r.manifest.products.len(), 7);
        for a in &r.files {
            assert_eq!(artifact(&dir, &a.path).unwrap(), *a);
        }
        for p in &r.manifest.products {
            let a = r.files.iter().find(|a| a.path == p.file).unwrap();
            assert_eq!((a.bytes, &a.sha256), (p.bytes, &p.sha256));
        }
        assert_eq!(list(&project).unwrap().len(), 1);

        // Copy: fresh folder only, outside the project, every digest re-checked.
        let to = temp("export");
        copy(&project, id, &to, &cancel).unwrap();
        for a in &r.files {
            assert_eq!(artifact(&to, &a.path).unwrap(), *a);
        }
        assert_eq!(
            copy(&project, id, &to, &cancel).err(),
            Some("INVALID_EXPORT")
        );
        let inside = project.join("export");
        fs::create_dir(&inside).unwrap();
        assert_eq!(
            copy(&project, id, &inside, &cancel).err(),
            Some("INVALID_EXPORT")
        );
        let fresh = temp("export-bad");
        let dsm = fs::read(dir.join("DSM.tif")).unwrap();
        let mut bad = dsm.clone();
        bad[200] ^= 1;
        fs::write(dir.join("DSM.tif"), bad).unwrap();
        assert_eq!(
            copy(&project, id, &fresh, &cancel).err(),
            Some("INVALID_PHOTO_RECEIPT")
        );
        assert!(fs::read_dir(&fresh).unwrap().next().is_none());
        fs::write(dir.join("DSM.tif"), dsm).unwrap();

        // A receipt naming a file outside the run is refused before anything is
        // read, written or cleaned up.
        let receipt = run_store::run_dir(&project, RUNS, id)
            .unwrap()
            .join(run_store::RECEIPT);
        let good = fs::read(&receipt).unwrap();
        let victim = temp("victim");
        let thesis = victim.join("thesis.docx");
        fs::write(&thesis, b"keep").unwrap();
        let evil_to = victim.join("out");
        fs::create_dir(&evil_to).unwrap();
        for p in [thesis.to_str().unwrap(), "../thesis.docx", "sub/DSM.tif"] {
            let mut evil = r.clone();
            evil.files[0].path = p.to_owned();
            fs::write(&receipt, serde_json::to_vec(&evil).unwrap()).unwrap();
            let e = copy(&project, id, &evil_to, &cancel).err();
            assert_eq!(fs::read(&thesis).unwrap(), b"keep", "{p}");
            assert_eq!(e, Some("INVALID_PHOTO_RECEIPT"), "{p}");
            assert_eq!(open(&project, id).err(), Some("INVALID_PHOTO_RECEIPT"));
        }
        fs::write(&receipt, good).unwrap();
        fs::remove_dir_all(&victim).unwrap();

        // Refusals publish nothing.
        let wrong = "0".repeat(64);
        let bad_cloud = Dense {
            sha256: &wrong,
            ..dense
        };
        assert_eq!(
            run(Uuid::new_v4(), options, &bad_cloud).err(),
            Some("INVALID_CLOUD")
        );
        let laz_only = Options {
            las: false,
            ..options
        };
        assert_eq!(
            run(Uuid::new_v4(), laz_only, &dense).err(),
            Some("INVALID_PRODUCT_OPTIONS")
        );
        let other = Sparse {
            id: Uuid::new_v4(),
            ..sparse
        };
        assert_eq!(
            build(
                &project,
                Uuid::new_v4(),
                other,
                aid,
                &dense,
                options,
                &cancel,
                none
            )
            .err(),
            Some("PHOTO_MODEL_MISMATCH")
        );
        let runs = project.join(RUNS);
        assert_eq!(fs::read_dir(&runs).unwrap().count(), 1);
        let fakes: Vec<PathBuf> = (0..7)
            .map(|_| runs.join(Uuid::new_v4().to_string()))
            .collect();
        for f in &fakes {
            fs::create_dir(f).unwrap();
        }
        assert_eq!(
            run(Uuid::new_v4(), options, &dense).err(),
            Some("PHOTO_RECONSTRUCTION_LIMIT")
        );
        for f in &fakes {
            fs::remove_dir(f).unwrap();
        }
        delete(&project, id).unwrap();
        assert!(fs::read_dir(&runs).unwrap().next().is_none());
        for d in [&project, &to, &fresh] {
            fs::remove_dir_all(d).unwrap();
        }
    }
}
