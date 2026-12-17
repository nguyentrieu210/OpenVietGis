//! SPEC 099 processing report job: the ReportModel of one sparse root with the
//! optional stored GCP alignment (097 T001), products run (097 T002) and
//! textured model (`photogrammetry-models/<id>/`, SPEC 098), and its A4 PDF.
//! SPEC 100: a "Tối ưu camera" run (`georef_job`) can be the georeference instead.
use super::{
    alignment_job, cog,
    georef::Role,
    georef_io::Geoid,
    georef_job::{self, PriorSource},
    model3d,
    products::Manifest,
    products_job,
    report_model::{self as rm, ReportModel},
    report_pdf::{self, Thumbnail},
    run_store::{self, Sparse},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub const MODELS: &str = "photogrammetry-models";
const THUMB: u32 = 512;

pub struct Request<'a> {
    pub sparse: Sparse<'a>,
    /// Images in the dataset, aligned or not.
    pub total: u32,
    pub input_sha256: &'a str,
    pub alignment_id: Option<Uuid>,
    pub products_id: Option<Uuid>,
    pub model_id: Option<Uuid>,
    /// SPEC 100: a "Tối ưu camera" run, never with `alignment_id`.
    pub optimized_id: Option<Uuid>,
}
type Products = Option<(PathBuf, products_job::Receipt)>;

/// FR-009: a products run joins only the report of its own georeference: the
/// same GCP alignment, or (SPEC 100) the same run with the same `georef.json`.
fn same_source(p: &products_job::Receipt, q: &Request<'_>, run: Option<(&str, &str)>) -> bool {
    let from = p.manifest.optimized.as_ref();
    p.sparse_id == q.sparse.id
        && p.model_sha256 == q.sparse.model_sha256
        && from.map(|o| (o.id.as_str(), o.georef_sha256.as_str())) == run
        && (run.is_some() || Some(p.alignment_id) == q.alignment_id)
}
fn label(p: PriorSource) -> &'static str {
    match p {
        PriorSource::None => "Không dùng",
        PriorSource::Metadata => "Vị trí trong ảnh (EXIF/XMP)",
        PriorSource::Ppk => "PPK",
    }
}
fn rows(id: Uuid, m: &Manifest) -> Vec<rm::Product> {
    m.products
        .iter()
        .map(|p| rm::Product {
            id: id.to_string(),
            kind: p.kind.clone(),
            epsg: Some(m.epsg),
            vertical_datum: m.vertical_datum.clone(),
            gsd_m: p.gsd,
            size_px: p.width.zip(p.height).map(|(w, h)| [w, h]),
            extent: Some(p.extent),
            points: p.points,
            bytes: Some(p.bytes),
        })
        .collect()
}
/// The report of `q`; sections that did not run stay `None`.
pub fn build(
    project: &Path,
    q: &Request<'_>,
    cancel: &AtomicBool,
) -> Result<ReportModel, &'static str> {
    Ok(assemble(project, q, cancel)?.0)
}
/// The report and its PDF, with DSM and ortho thumbnails from the products run.
pub fn pdf(
    project: &Path,
    q: &Request<'_>,
    cancel: &AtomicBool,
) -> Result<(ReportModel, Vec<u8>), &'static str> {
    let (m, products) = assemble(project, q, cancel)?;
    let (mut dsm, mut ortho) = (None, None);
    if let Some((dir, r)) = &products {
        dsm = thumbnail(dir, r, "DSM.tif", cancel)?;
        ortho = thumbnail(dir, r, "Orthomosaic.tif", cancel)?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    let b =
        report_pdf::render(&m, dsm.as_ref(), ortho.as_ref()).map_err(|_| "PHOTO_REPORT_FAILED")?;
    Ok((m, b))
}
/// Thumbnail of one COG of the run, read only once its SHA-256 matches the receipt.
fn thumbnail(
    dir: &Path,
    r: &products_job::Receipt,
    name: &str,
    cancel: &AtomicBool,
) -> Result<Option<Thumbnail>, &'static str> {
    let Some(a) = r.files.iter().find(|a| a.path == name) else {
        return Ok(None);
    };
    if products_job::artifact(dir, name)? != *a {
        return Err("PHOTO_MODEL_MISMATCH");
    }
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    let path = dir.join(name);
    let info = cog::inspect(&path).map_err(|_| "PHOTO_REPORT_FAILED")?;
    // The smallest overview that still fills the thumbnail.
    let level = info
        .levels
        .iter()
        .rposition(|l| l.width.max(l.height) >= THUMB)
        .unwrap_or(0);
    let (w, h) = (info.levels[level].width, info.levels[level].height);
    let px = cog::read_level(&path, &info, level).map_err(|_| "PHOTO_REPORT_FAILED")?;
    Ok(match info.kind {
        cog::Kind::Float32 => {
            let z: Vec<f32> = px
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            report_pdf::dsm_thumbnail(w, h, &z, THUMB)
        }
        cog::Kind::Rgba => report_pdf::rgba_thumbnail(w, h, &px, THUMB),
    })
}
fn assemble(
    project: &Path,
    q: &Request<'_>,
    cancel: &AtomicBool,
) -> Result<(ReportModel, Products), &'static str> {
    let stopped = || cancel.load(Ordering::Acquire);
    let check = || if stopped() { Err("CANCELLED") } else { Ok(()) };
    // SPEC 100: one report states one georeference.
    if q.optimized_id.is_some() && q.alignment_id.is_some() {
        return Err("PHOTO_REPORT_SOURCE_CONFLICT");
    }
    if (q.products_id.is_some() || q.model_id.is_some())
        && q.alignment_id.is_none()
        && q.optimized_id.is_none()
    {
        return Err("PHOTO_ALIGNMENT_REQUIRED");
    }
    let optimized = match q.optimized_id {
        Some(id) => {
            let (r, request) = georef_job::completed(project, id)?;
            if r.sparse_id != q.sparse.id || r.model_sha256 != q.sparse.model_sha256 {
                return Err("PHOTO_MODEL_MISMATCH");
            }
            // The run's geoid converts GCP heights only when the height kinds differ.
            let geoid = match r.report.geoid_sha256.as_deref() {
                Some(sha) if request.settings.gcp_crs != r.report.output_crs => {
                    Some(georef_job::load_geoid(project, sha)?)
                }
                _ => None,
            };
            Some((id, r, request, geoid))
        }
        None => None,
    };
    let alignment = match q.alignment_id {
        Some(id) => {
            let (r, aligned) = alignment_job::reopen(project, id, q.sparse.root, cancel)?;
            if r.sparse_id != q.sparse.id || r.model_sha256 != q.sparse.model_sha256 {
                return Err("PHOTO_MODEL_MISMATCH");
            }
            let (_, request) = alignment_job::stored(project, id)?;
            Some((r, request, aligned))
        }
        None => None,
    };
    check()?;
    let s = rm::from_sparse_job(
        q.sparse.root,
        q.sparse.model_sha256,
        q.total,
        q.sparse.registered,
        alignment.as_ref().map(|a| &a.2),
        cancel,
    )
    .map_err(|e| {
        if e == rm::Error::Cancelled || stopped() {
            "CANCELLED"
        } else {
            "PHOTO_REPORT_FAILED"
        }
    })?;
    let mut m = ReportModel::new(
        q.sparse.id.to_string(),
        q.input_sha256.into(),
        q.sparse.model_sha256.into(),
        s,
    );
    if let Some((a, request, _)) = alignment {
        let residuals: Vec<rm::Residual> =
            a.checkpoint_residuals.into_iter().map(Into::into).collect();
        m.control = Some(rm::Control {
            alignment_id: a.job_id.to_string(),
            marks: request
                .marks
                .iter()
                .map(|k| rm::Mark {
                    id: k.id.clone(),
                    role: match k.role {
                        Role::Control => "control",
                        Role::Checkpoint => "checkpoint",
                    }
                    .into(),
                    target: k.target,
                    sigma_m: k.sigma_m,
                    images: k.images.len() as u32,
                })
                .collect(),
            rejected_controls: a.rejected_controls,
            control_residuals: None,
            control_rmse_m: None,
            check_count: a.check_count as u32,
            check_xy_rmse_m: a.xy_rmse,
            check_z_rmse_m: a.z_rmse,
            check_max_3d_m: a.max_3d,
            check_rmse_m: Some(rm::Rmse::of_residuals(&residuals)),
            check_residuals: Some(residuals),
        });
        m.crs = Some(rm::Crs {
            epsg: a.epsg,
            name: rm::crs_name(a.epsg),
            vertical_datum: a.vertical_datum,
            geoid: None,
        });
        m.parameters = rm::alignment_parameters(&alignment_job::policy(&request));
    }
    if let Some((id, r, request, geoid)) = &optimized {
        let grid = geoid.as_ref().map(Geoid::grid);
        m.apply_georef(
            &id.to_string(),
            &r.report,
            &request.gcps,
            &request.settings,
            label(r.prior_source),
            grid.as_ref(),
        )
        .map_err(|_| "INVALID_PHOTO_RECEIPT")?;
    }
    check()?;
    let products = match q.products_id {
        Some(id) => {
            let (dir, p) = products_job::open(project, id)?;
            let run = optimized
                .as_ref()
                .map(|(id, r, ..)| (id.to_string(), r.georef_sha256.as_str()));
            if !same_source(&p, q, run.as_ref().map(|(i, s)| (i.as_str(), *s))) {
                return Err("PHOTO_MODEL_MISMATCH");
            }
            m.products = Some(rows(id, &p.manifest));
            Some((dir, p))
        }
        None => None,
    };
    check()?;
    if let Some(id) = q.model_id {
        let dir = run_store::run_dir(project, MODELS, id)?;
        let r = model3d::open(&dir, id).map_err(|_| "INVALID_PHOTO_RECEIPT")?;
        // The model must come from the products run of this report.
        if Some(r.product_id) != q.products_id {
            return Err("PHOTO_MODEL_MISMATCH");
        }
        m.mesh = Some(rm::Mesh {
            vertices: r.vertices as u64,
            faces: r.triangles as u64,
            texture_px: Some([r.mapping.width, r.mapping.height]),
        });
    }
    check()?;
    Ok((m, products))
}

#[cfg(test)]
mod tests {
    use super::super::{
        alignment_job::tests::fixture_with, products_job::tests as pj,
        report_model::tests::camera_bin,
    };
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-report-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    /// The alignment fixture with a real PINHOLE `cameras.bin` (outside the model digest).
    fn sparse_root(project: &Path) -> (PathBuf, String, alignment_job::Request) {
        let root = project.join("sparse");
        let (sha, q) = fixture_with(&root, pj::down);
        fs::write(
            root.join("sparse/0/cameras.bin"),
            camera_bin(&[(1, 1, &[0.5, 0.5, 0.25, 0.25])]),
        )
        .unwrap();
        (root, sha, q)
    }
    #[test]
    fn sparse_only_report_leaves_every_other_section_unrun() {
        let project = temp("sparse");
        let (root, sha, _) = sparse_root(&project);
        let cancel = AtomicBool::new(false);
        let mut q = Request {
            sparse: Sparse {
                root: &root,
                id: Uuid::new_v4(),
                model_sha256: &sha,
                registered: 2,
            },
            total: 2,
            input_sha256: &sha,
            alignment_id: None,
            products_id: None,
            model_id: None,
            optimized_id: None,
        };
        let (m, pdf) = pdf(&project, &q, &cancel).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert_eq!((m.summary.images_total, m.summary.images_aligned), (2, 2));
        let v = serde_json::to_value(&m).unwrap();
        for k in ["control", "crs", "products", "mesh", "camera_locations"] {
            assert!(v[k].is_null(), "{k}");
        }
        assert!(m.parameters.is_empty());
        q.products_id = Some(Uuid::new_v4());
        assert_eq!(
            build(&project, &q, &cancel).err(),
            Some("PHOTO_ALIGNMENT_REQUIRED")
        );
        q.products_id = None;
        cancel.store(true, Ordering::Release);
        assert_eq!(build(&project, &q, &cancel).err(), Some("CANCELLED"));
        fs::remove_dir_all(&project).unwrap();
    }
    #[test]
    fn a_product_joins_only_its_own_georeference() {
        let project = temp("joined");
        let (root, sha, gcp) = sparse_root(&project);
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered: 2,
        };
        let cancel = AtomicBool::new(false);
        let (aid, other) = (Uuid::new_v4(), Uuid::new_v4());
        for id in [aid, other] {
            alignment_job::publish(&project, id, sparse, &gcp, &cancel).unwrap();
        }
        let pid = Uuid::new_v4();
        let products = pj::products(&project, pid, sparse, aid);
        let mut q = Request {
            sparse,
            total: 2,
            input_sha256: &sha,
            alignment_id: Some(aid),
            products_id: Some(pid),
            model_id: None,
            optimized_id: None,
        };
        assert!(same_source(&products, &q, None));
        assert!(!same_source(
            &products,
            &q,
            Some((pid.to_string().as_str(), "s"))
        ));
        let (m, pdf) = pdf(&project, &q, &cancel).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let c = m.control.as_ref().unwrap();
        assert_eq!((c.marks.len(), c.check_count), (7, 3));
        assert_eq!(m.crs.as_ref().unwrap().epsg, 32648);
        assert!(!m.parameters.is_empty());
        let rows = m.products.as_ref().unwrap();
        assert_eq!(rows.len(), products.manifest.products.len());
        assert!(rows
            .iter()
            .all(|r| r.id == pid.to_string() && r.epsg == Some(32648)));
        let (dir, _) = products_job::open(&project, pid).unwrap();
        let t = thumbnail(&dir, &products, "DSM.tif", &cancel)
            .unwrap()
            .unwrap();
        assert!(t.width > 0 && t.rgb.len() == (t.width * t.height * 3) as usize);
        thumbnail(&dir, &products, "Orthomosaic.tif", &cancel).unwrap();
        // Another alignment, or none, refuses the run before any section is read.
        q.alignment_id = Some(other);
        assert!(!same_source(&products, &q, None));
        assert_eq!(
            build(&project, &q, &cancel).err(),
            Some("PHOTO_MODEL_MISMATCH")
        );
        q.alignment_id = None;
        assert_eq!(
            build(&project, &q, &cancel).err(),
            Some("PHOTO_ALIGNMENT_REQUIRED")
        );
        let elsewhere = Request {
            sparse: Sparse {
                id: Uuid::new_v4(),
                ..sparse
            },
            alignment_id: Some(aid),
            ..q
        };
        assert!(!same_source(&products, &elsewhere, None));
        fs::remove_dir_all(&project).unwrap();
    }
    #[test]
    fn an_optimized_run_is_the_only_georeference_and_refusals_write_nothing() {
        let project = temp("optimized");
        let root = project.join("sparse");
        fs::create_dir_all(&root).unwrap();
        let (sha, registered, gcps) = georef_job::tests::sparse_root(&root);
        fs::write(
            root.join("sparse/0/cameras.bin"),
            camera_bin(&[(1, 1, &[3000., 3000., 2000., 1500.])]),
        )
        .unwrap();
        let sparse = Sparse {
            root: &root,
            id: Uuid::new_v4(),
            model_sha256: &sha,
            registered,
        };
        let (id, cancel) = (Uuid::new_v4(), AtomicBool::new(false));
        let request = georef_job::tests::request(gcps);
        let none = std::collections::HashMap::new();
        georef_job::optimize(&project, id, sparse, &request, &[], &none, &cancel).unwrap();
        let q = Request {
            sparse,
            total: registered as u32,
            input_sha256: &sha,
            alignment_id: None,
            products_id: None,
            model_id: None,
            optimized_id: Some(id),
        };
        let (m, pdf) = pdf(&project, &q, &cancel).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert_eq!(m.optimized_id, Some(id.to_string()));
        assert_eq!(m.control.as_ref().unwrap().alignment_id, id.to_string());
        assert!(m.crs.is_some() && m.products.is_none());
        let refused = [
            (
                Request {
                    alignment_id: Some(Uuid::new_v4()),
                    ..q
                },
                "PHOTO_REPORT_SOURCE_CONFLICT",
            ),
            (
                Request {
                    sparse: Sparse {
                        id: Uuid::new_v4(),
                        ..sparse
                    },
                    ..q
                },
                "PHOTO_MODEL_MISMATCH",
            ),
            (
                Request {
                    optimized_id: Some(Uuid::new_v4()),
                    ..q
                },
                "INVALID_PHOTO_RECEIPT",
            ),
            (
                Request {
                    products_id: Some(Uuid::new_v4()),
                    ..q
                },
                "INVALID_PHOTO_RECEIPT",
            ),
        ];
        for (r, code) in refused {
            assert_eq!(pdf(&project, &r, &cancel).err(), Some(code));
        }
        fs::remove_dir_all(&project).unwrap();
    }
}
