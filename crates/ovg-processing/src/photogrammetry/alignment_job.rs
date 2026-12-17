//! SPEC 097 GCP alignment as a stored run: the qualified similarity of a sparse
//! root to WGS 84 / UTM (`flight::qualify_saved_model`), published through
//! `run_store` as `photogrammetry-alignments/<id>/` and requalified from its
//! request whenever it is reopened.
use super::{
    control_network::{CheckpointResidual, Policy, Role as NetworkRole},
    flight::{self, GroundMark, ImageMark, QualifiedAlignment},
    gcp,
    georef::Role,
    run_store::{self, Sparse},
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub const RUNS: &str = "photogrammetry-alignments";
const MAX_RUNS: usize = 32;
const CAP: u64 = 2 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkImage {
    pub view_id: u32,
    pub pixel: [f64; 2],
    pub sigma_px: f64,
}
/// A surveyed point in `Request::epsg`, marked on the undistorted model images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub id: String,
    pub role: Role,
    pub target: [f64; 3],
    pub sigma_m: f64,
    pub images: Vec<MarkImage>,
}
/// `request.json`: the GCP file of the removed Desktop, version 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub model_sha256: String,
    pub epsg: u16,
    pub vertical_datum: String,
    pub max_control_residual_m: f64,
    pub max_xy_rmse_m: f64,
    pub max_z_rmse_m: f64,
    pub max_check_3d_m: f64,
    pub marks: Vec<Mark>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub job_id: Uuid,
    pub sparse_id: Uuid,
    pub model_sha256: String,
    pub registered: usize,
    pub epsg: u16,
    pub vertical_datum: String,
    pub control_count: usize,
    pub check_count: usize,
    pub xy_rmse: f64,
    pub z_rmse: f64,
    pub max_3d: f64,
    pub rejected_controls: Vec<String>,
    pub checkpoint_residuals: Vec<CheckpointResidual>,
}
pub fn policy(q: &Request) -> Policy {
    Policy {
        // Two rays per mark, as Flycam marks them (Framework 030 FR-004).
        triangulation: gcp::Policy {
            min_views: 2,
            min_angle_deg: 1.,
            max_error_px: 2.,
            max_hypotheses: 128,
        },
        min_controls: 3,
        min_checks: 3,
        max_control_residual_m: q.max_control_residual_m,
        max_xy_rmse_m: q.max_xy_rmse_m,
        max_z_rmse_m: q.max_z_rmse_m,
        max_check_3d_m: q.max_check_3d_m,
        max_trials: 512,
    }
}
/// Structure of a request, before any model is read.
fn check(q: &Request) -> Result<(), &'static str> {
    let thresholds = [
        q.max_control_residual_m,
        q.max_xy_rmse_m,
        q.max_z_rmse_m,
        q.max_check_3d_m,
    ];
    if q.version != 1
        || !super::digest(&q.model_sha256)
        || q.marks.len() > 512
        || q.marks.iter().any(|m| m.images.len() > 64)
        || !thresholds
            .iter()
            .all(|v| v.is_finite() && *v > 0. && *v <= 10.)
    {
        return Err("INVALID_GCP");
    }
    let count = |r: Role| q.marks.iter().filter(|m| m.role == r).count();
    if count(Role::Control) < 3 || count(Role::Checkpoint) < 3 {
        return Err("GCP_TOO_FEW_POINTS");
    }
    Ok(())
}
/// Qualify `q` on the sparse root. A root that no longer holds the recorded
/// model gives `PHOTO_MODEL_MISMATCH`.
pub fn qualify(
    sparse: Sparse<'_>,
    q: &Request,
    cancel: &AtomicBool,
) -> Result<QualifiedAlignment, &'static str> {
    check(q)?;
    if q.model_sha256 != sparse.model_sha256 {
        return Err("PHOTO_MODEL_MISMATCH");
    }
    let images: Vec<Vec<ImageMark>> = q
        .marks
        .iter()
        .map(|m| {
            m.images
                .iter()
                .map(|o| ImageMark {
                    view_id: o.view_id,
                    pixel: o.pixel,
                    sigma_px: o.sigma_px,
                })
                .collect()
        })
        .collect();
    let marks: Vec<GroundMark<'_>> = q
        .marks
        .iter()
        .zip(&images)
        .map(|(m, o)| GroundMark {
            id: &m.id,
            role: match m.role {
                Role::Control => NetworkRole::Control,
                Role::Checkpoint => NetworkRole::Checkpoint,
            },
            target: m.target,
            sigma_m: m.sigma_m,
            images: o,
        })
        .collect();
    flight::qualify_saved_model(
        sparse.root,
        sparse.model_sha256,
        sparse.registered,
        q.epsg,
        &q.vertical_datum,
        &marks,
        policy(q),
        cancel,
    )
    .map_err(|e| match e {
        _ if cancel.load(Ordering::Acquire) => "CANCELLED",
        flight::Error::Checkpoint => "GCP_CHECKPOINT_FAILED",
        // Tell a changed model from a bad mark; only on this failure path.
        flight::Error::Invalid | flight::Error::Io(_) => {
            match flight::reopen_model(sparse.root, sparse.model_sha256, sparse.registered, cancel)
            {
                Ok(_) => "INVALID_GCP",
                Err(_) => "PHOTO_MODEL_MISMATCH",
            }
        }
        _ => "GCP_QUALIFICATION_FAILED",
    })
}
fn receipt(id: Uuid, sparse: Sparse<'_>, q: &Request, a: &QualifiedAlignment) -> Receipt {
    let r = &a.report;
    Receipt {
        job_id: id,
        sparse_id: sparse.id,
        model_sha256: q.model_sha256.clone(),
        registered: sparse.registered,
        epsg: q.epsg,
        vertical_datum: q.vertical_datum.clone(),
        control_count: r.fitted.len(),
        check_count: r.check.count,
        xy_rmse: r.check.xy_rmse,
        z_rmse: r.check.z_rmse,
        max_3d: r.check.max_3d,
        rejected_controls: r.rejected_controls.clone(),
        checkpoint_residuals: r
            .checkpoint_residuals
            .iter()
            .map(|c| CheckpointResidual {
                id: c.id.clone(),
                delta_m: c.delta_m,
                distance_m: c.distance_m,
            })
            .collect(),
    }
}
/// Qualify and store alignment `id`. Every refusal leaves no run folder.
pub fn publish(
    project: &Path,
    id: Uuid,
    sparse: Sparse<'_>,
    q: &Request,
    cancel: &AtomicBool,
) -> Result<(Receipt, QualifiedAlignment), &'static str> {
    check(q)?;
    let stage = run_store::stage(project, RUNS, id, MAX_RUNS, "PHOTO_ALIGNMENT_LIMIT")?;
    let aligned = qualify(sparse, q, cancel)?;
    let request = serde_json::to_vec_pretty(q).map_err(|_| "INVALID_GCP")?;
    run_store::write_new(&stage.path().join("request.json"), &request)?;
    let r = receipt(id, sparse, q, &aligned);
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    stage.publish(&r)?;
    Ok((r, aligned))
}
/// Stored alignments, by id.
pub fn list(project: &Path) -> Result<Vec<Receipt>, &'static str> {
    run_store::list(project, RUNS, CAP)
}
/// Stored alignment `id`: its receipt and `request.json`, checked against each other.
pub fn stored(project: &Path, id: Uuid) -> Result<(Receipt, Request), &'static str> {
    let r: Receipt = run_store::receipt(project, RUNS, id, CAP)?;
    let dir = run_store::run_dir(project, RUNS, id)?;
    let q: Request = run_store::read_json(&dir.join("request.json"), CAP)?;
    if q.model_sha256 != r.model_sha256 || q.epsg != r.epsg || q.vertical_datum != r.vertical_datum
    {
        return Err("INVALID_PHOTO_RECEIPT");
    }
    Ok((r, q))
}
/// Reopen alignment `id` on its sparse root: requalified from `request.json`.
pub fn reopen(
    project: &Path,
    id: Uuid,
    sparse_root: &Path,
    cancel: &AtomicBool,
) -> Result<(Receipt, QualifiedAlignment), &'static str> {
    let (r, q) = stored(project, id)?;
    let sparse = Sparse {
        root: sparse_root,
        id: r.sparse_id,
        model_sha256: &r.model_sha256,
        registered: r.registered,
    };
    let aligned = qualify(sparse, &q, cancel)?;
    Ok((r, aligned))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-alignment-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn fixture(root: &Path) -> (String, Request) {
        fixture_with(root, |p| {
            [500000. + 2. * p[0], 1200000. + 2. * p[1], 100. + 2. * p[2]]
        })
    }
    /// Two pinhole views 1 m apart looking down +z with 2 × 2 JPEGs, and seven
    /// marks seen by both; `ground` maps a model point to its surveyed position.
    pub(crate) fn fixture_with(
        root: &Path,
        ground: impl Fn([f64; 3]) -> [f64; 3],
    ) -> (String, Request) {
        for d in ["model-text", "sparse/0", "dense/images", "dense/sparse"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        for n in ["cameras.bin", "images.bin", "points3D.bin"] {
            fs::write(root.join("sparse/0").join(n), n).unwrap();
            fs::write(root.join("dense/sparse").join(n), n).unwrap();
        }
        fs::write(
            root.join("model-text/cameras.txt"),
            "1 PINHOLE 2 2 0.5 0.5 0.25 0.25\n",
        )
        .unwrap();
        fs::write(
            root.join("model-text/images.txt"),
            "1 1 0 0 0 0 0 0 1 a.jpg\n\n2 1 0 0 0 -1 0 0 1 b.jpg\n\n",
        )
        .unwrap();
        let pts = [
            [0., 0., 10.],
            [2., 0., 10.],
            [0., 2., 10.],
            [2., 2., 11.],
            [1., 1., 12.],
            [3., 1., 10.],
            [1., 3., 11.],
        ];
        // The marks double as tie points seen by both views.
        let tie: String = pts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "{} {} {} {} 200 200 200 0.1 1 {i} 2 {i}\n",
                    i + 1,
                    p[0],
                    p[1],
                    p[2]
                )
            })
            .collect();
        fs::write(root.join("model-text/points3D.txt"), tie).unwrap();
        for n in ["a.jpg", "b.jpg"] {
            fs::write(
                root.join("dense/images").join(n),
                super::super::jpeg::tests::fixture(),
            )
            .unwrap();
        }
        let (views, _) = flight::text_views(&root.join("model-text"), 2).unwrap();
        let sha = flight::model_digest(root, &views, &AtomicBool::new(false)).unwrap();
        let marks = pts
            .iter()
            .enumerate()
            .map(|(i, p)| Mark {
                id: format!("{}{i}", if i < 4 { "C" } else { "Q" }),
                role: if i < 4 {
                    Role::Control
                } else {
                    Role::Checkpoint
                },
                target: ground(*p),
                sigma_m: 0.02,
                images: [0., 1.]
                    .iter()
                    .enumerate()
                    .map(|(k, c)| MarkImage {
                        view_id: k as u32 + 1,
                        pixel: [0.25 + 0.5 * (p[0] - c) / p[2], 0.25 + 0.5 * p[1] / p[2]],
                        sigma_px: 0.1,
                    })
                    .collect(),
            })
            .collect();
        let q = Request {
            version: 1,
            model_sha256: sha.clone(),
            epsg: 32648,
            vertical_datum: "WGS84 ellipsoidal".into(),
            max_control_residual_m: 0.05,
            max_xy_rmse_m: 0.05,
            max_z_rmse_m: 0.05,
            max_check_3d_m: 0.1,
            marks,
        };
        (sha, q)
    }
    #[test]
    fn stored_alignment_reopens_with_the_same_transform_and_refuses_another_model() {
        let project = temp("store");
        let root = project.join("sparse");
        let (sha, q) = fixture(&root);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered: 2,
        };
        let (id, cancel) = (Uuid::new_v4(), AtomicBool::new(false));
        let (r, a) = publish(&project, id, sparse, &q, &cancel).unwrap();
        assert_eq!((r.job_id, r.check_count, r.control_count), (id, 3, 4));
        assert!(r.xy_rmse < 0.01 && r.z_rmse < 0.01, "{r:?}");
        let (back, b) = reopen(&project, id, &root, &cancel).unwrap();
        assert_eq!((back.job_id, back.sparse_id), (id, sparse.id));
        let (x, y) = (a.transform(), b.transform());
        assert_eq!(
            (x.scale, x.rotation, x.offset),
            (y.scale, y.rotation, y.offset)
        );
        assert_eq!(list(&project).unwrap().len(), 1);
        fs::write(root.join("model-text/points3D.txt"), "# changed\n").unwrap();
        assert_eq!(
            reopen(&project, id, &root, &cancel).err(),
            Some("PHOTO_MODEL_MISMATCH")
        );
        assert_eq!(
            publish(&project, Uuid::new_v4(), sparse, &q, &cancel).err(),
            Some("PHOTO_MODEL_MISMATCH")
        );
        assert_eq!(list(&project).unwrap().len(), 1);
        fs::remove_dir_all(&project).unwrap();
    }
    #[test]
    fn too_few_checks_or_a_failed_check_publish_nothing() {
        let project = temp("refuse");
        let root = project.join("sparse");
        let (sha, q) = fixture(&root);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered: 2,
        };
        let cancel = AtomicBool::new(false);
        let mut two = q.clone();
        two.marks.pop();
        assert_eq!(
            publish(&project, Uuid::new_v4(), sparse, &two, &cancel).err(),
            Some("GCP_TOO_FEW_POINTS")
        );
        assert!(!project.join(RUNS).exists());
        let mut off = q.clone();
        off.marks[6].target[2] += 1.;
        assert_eq!(
            publish(&project, Uuid::new_v4(), sparse, &off, &cancel).err(),
            Some("GCP_CHECKPOINT_FAILED")
        );
        let mut bad = q.clone();
        bad.marks[0].images[0].view_id = 9;
        assert_eq!(
            publish(&project, Uuid::new_v4(), sparse, &bad, &cancel).err(),
            Some("INVALID_GCP")
        );
        cancel.store(true, Ordering::Release);
        assert_eq!(
            publish(&project, Uuid::new_v4(), sparse, &q, &cancel).err(),
            Some("CANCELLED")
        );
        assert!(fs::read_dir(project.join(RUNS)).unwrap().next().is_none());
        fs::remove_dir_all(&project).unwrap();
    }
}
