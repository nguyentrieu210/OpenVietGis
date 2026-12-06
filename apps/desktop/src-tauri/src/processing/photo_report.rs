//! SPEC 099: Metashape-style processing report of one sparse model, with an
//! optional GCP alignment and dense product. Returns the ReportModel; with
//! `pdf` it also writes the A4 PDF through the native save dialog.
use super::*;
use ovg_processing::photogrammetry::{ortho, preview, report_model as rm, report_pdf};
use sha2::{Digest, Sha256};

fn grid(g: &DenseGrid) -> ortho::Grid {
    ortho::Grid {
        origin_x: g.origin_x,
        origin_y: g.origin_y,
        gsd: g.gsd,
        width: g.width,
        height: g.height,
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn desktop_photo_report(
    window: WebviewWindow,
    host: State<'_, Host>,
    handle: Uuid,
    id: Uuid,
    sparse_id: Uuid,
    alignment_id: Option<Uuid>,
    product_id: Option<Uuid>,
    optimized_id: Option<Uuid>,
    pdf: bool,
) -> Reply<Option<rm::ReportModel>> {
    let app = window.app_handle().clone();
    crate::run(window, host.inner().clone(), move |h| {
        let project = h.photo_project_dir(handle)?;
        let guard = acquire(handle, id, JobKind::Report)?;
        let cancel = &guard.0.cancel;
        let stopped = || cancel.load(Ordering::Acquire) || h.generation(handle).is_err();
        // SPEC 100: one report states one georeference; a product must come from it.
        if optimized_id.is_some() && alignment_id.is_some() {
            return Err("PHOTO_REPORT_SOURCE_CONFLICT");
        }
        if product_id.is_some() && alignment_id.is_none() && optimized_id.is_none() {
            return Err("PHOTO_ALIGNMENT_REQUIRED");
        }
        let sparse = sparse_receipt(&project, sparse_id)?;
        let dataset = read_dataset(&project)?.ok_or("PHOTO_DATASET_REQUIRED")?;
        if dataset.manifest_sha256 != sparse.input_sha256 {
            return Err("PHOTO_MODEL_MISMATCH");
        }
        let root = project
            .join("photogrammetry-reconstruction")
            .join(sparse_id.to_string());
        let alignment = match alignment_id {
            Some(aid) => {
                let aroot = alignment_path(&project, aid)?;
                let a: AlignmentReceipt =
                    read_json(&aroot.join("receipt.json"), ALIGNMENT_RECEIPT_LIMIT)?;
                let q: GcpFile = read_json(&aroot.join("gcp.json"), 2 << 20)?;
                if a.job_id != aid
                    || a.sparse_id != sparse_id
                    || a.model_sha256 != sparse.model_sha256
                    || q.epsg != a.epsg
                    || q.vertical_datum != a.vertical_datum
                {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
                // Re-qualifying gives the verified transform for heights, GSD and camera errors.
                let aligned = qualify_gcp(&root, &sparse, &q, cancel)?;
                Some((a, q, aligned))
            }
            None => None,
        };
        let optimized = match optimized_id {
            Some(oid) => {
                let (q, r) = georef::completed(&project, oid)?;
                if q.sparse_id != sparse_id || q.model_sha256 != sparse.model_sha256 {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
                Some((oid, q, r))
            }
            None => None,
        };
        let s = rm::from_sparse_job(
            &root,
            &sparse.model_sha256,
            sparse.total as u32,
            sparse.registered,
            alignment.as_ref().map(|(_, _, q)| q),
            cancel,
        )
        .map_err(|e| {
            if stopped() || e == rm::Error::Cancelled {
                "CANCELLED"
            } else {
                eprintln!("photo report failed: {e:?}");
                "PHOTO_REPORT_FAILED"
            }
        })?;
        let mut m = rm::ReportModel::new(
            sparse_id.to_string(),
            sparse.input_sha256.clone(),
            sparse.model_sha256.clone(),
            s,
        );
        if let Some((a, q, _)) = alignment {
            let residuals: Option<Vec<rm::Residual>> = a
                .checkpoint_residuals
                .map(|v| v.into_iter().map(Into::into).collect());
            m.control = Some(rm::Control {
                alignment_id: a.job_id.to_string(),
                marks: q
                    .marks
                    .iter()
                    .map(|k| rm::Mark {
                        id: k.id.clone(),
                        role: k.role.clone(),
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
                check_rmse_m: residuals.as_deref().map(rm::Rmse::of_residuals),
                check_residuals: residuals,
            });
            m.crs = Some(rm::Crs {
                epsg: a.epsg,
                name: rm::crs_name(a.epsg),
                vertical_datum: a.vertical_datum,
                geoid: None,
            });
            m.parameters = rm::alignment_parameters(&gcp_policy(&q));
        }
        if let Some((oid, q, r)) = optimized {
            // The run's geoid grid converts GCP heights only when the CRS differs.
            let geoid = match q.report.geoid_sha256.as_deref() {
                Some(sha) if r.settings.gcp_crs != q.report.output_crs => {
                    Some(georef::load_geoid(&project, sha)?)
                }
                _ => None,
            };
            let grid = geoid.as_ref().map(|g| g.grid());
            m.apply_georef(
                &oid.to_string(),
                &q.report,
                &r.gcps,
                &r.settings,
                q.prior_source.label(),
                grid.as_ref(),
            )
            .map_err(|_| "INVALID_PHOTO_RECEIPT")?;
        }
        let (mut dsm, mut overview) = (None, None);
        if let Some(pid) = product_id {
            let (proot, p) = product(&project, pid)?;
            if p.alignment_id != alignment_id
                || p.optimized_id != optimized_id
                || p.model_sha256 != sparse.model_sha256
            {
                return Err("PHOTO_MODEL_MISMATCH");
            }
            // The run must still be the one the dense job recorded.
            if let Some(oid) = optimized_id {
                let o = georef::optimized_run(&project, oid)?;
                if p.georef_sha256.as_ref() != Some(&o.georef_sha256) {
                    return Err("PHOTO_MODEL_MISMATCH");
                }
            }
            let g = grid(&p.grid);
            m.products = Some(rm::dense_products(
                &pid.to_string(),
                p.epsg,
                &p.vertical_datum,
                g,
                p.points,
                p.cloud_bytes,
            ));
            m.parameters
                .extend(rm::dense_parameters(g, p.grid.min_coverage));
            if pdf {
                let n = u64::from(g.width) * u64::from(g.height);
                let path = proot.join("dem.raw");
                let meta = fs::symlink_metadata(&path).map_err(|_| "INVALID_SURFACE")?;
                if !meta.file_type().is_file() || meta.len() != n * 4 {
                    return Err("INVALID_SURFACE");
                }
                let mut b = Vec::with_capacity(n as usize * 4);
                File::open(path)
                    .map_err(|_| "INVALID_SURFACE")?
                    .take(n * 4 + 1)
                    .read_to_end(&mut b)
                    .map_err(|_| "INVALID_SURFACE")?;
                if b.len() as u64 != n * 4 || format!("{:x}", Sha256::digest(&b)) != p.dsm_sha256 {
                    return Err("INVALID_SURFACE");
                }
                let z: Vec<f32> = b
                    .chunks_exact(4)
                    .map(|q| f32::from_le_bytes([q[0], q[1], q[2], q[3]]))
                    .collect();
                drop(b);
                dsm = report_pdf::dsm_thumbnail(g.width, g.height, &z, 512);
                drop(z);
                let runs = project.join("photogrammetry-preview");
                let proot = runs.join(pid.to_string());
                for d in [
                    &runs,
                    &proot,
                    &proot.join("objects"),
                    &proot.join("revisions"),
                    &proot.join("checkpoints"),
                ] {
                    if !fs::symlink_metadata(d)
                        .map_err(|_| "INVALID_PREVIEW")?
                        .file_type()
                        .is_dir()
                    {
                        return Err("INVALID_PREVIEW");
                    }
                }
                let o = preview::read(&proot, 512, stopped).map_err(|e| {
                    if matches!(e, preview::Error::Cancelled) {
                        "CANCELLED"
                    } else {
                        "INVALID_PREVIEW"
                    }
                })?;
                overview = report_pdf::rgba_thumbnail(o.info.width, o.info.height, &o.rgba, 512);
            }
        }
        if stopped() {
            return Err("CANCELLED");
        }
        if pdf {
            let bytes = report_pdf::render(&m, dsm.as_ref(), overview.as_ref()).map_err(|e| {
                eprintln!("photo report pdf failed: {e:?}");
                "PHOTO_REPORT_FAILED"
            })?;
            let name = format!("bao-cao-xu-ly-{}.pdf", &sparse_id.to_string()[..8]);
            let Some(file) = app
                .dialog()
                .file()
                .add_filter("PDF", &["pdf"])
                .set_file_name(name)
                .blocking_save_file()
            else {
                return Ok(None);
            };
            let path = file.into_path().map_err(|_| "INVALID_STORAGE")?;
            if stopped() {
                return Err("CANCELLED");
            }
            crate::layout_pdf::save_new(&path, &bytes)?;
        }
        Ok(Some(m))
    })
    .await
}
