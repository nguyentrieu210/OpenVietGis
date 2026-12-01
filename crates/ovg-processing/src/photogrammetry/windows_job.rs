//! Trusted host-side bridge for Windows CPU reconstruction jobs.
//! This does not register Desktop IPC or grant production provider capabilities.
//! The caller owns private project paths, generation cancellation and OS isolation.
use super::{
    colmap, flight,
    local_worker::{ApprovedPack, Limits, Prepared},
    windows_worker::Error,
    Device,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct DatasetIdentity {
    pub manifest_sha256: String,
    pub count: u32,
    pub bytes: u64,
}

pub struct JobScope<'a> {
    /// Existing immutable staged project input (images + input-manifest.json).
    pub input: &'a Path,
    /// Host-owned reconstruction directory. Job root is derived from the UUID.
    pub runs: &'a Path,
    pub id: Uuid,
    pub dataset: &'a DatasetIdentity,
}

pub struct PrepareRequest<'a> {
    pub scope: JobScope<'a>,
    pub pack: &'a ApprovedPack,
    pub config: &'a colmap::Config,
    pub limits: Limits,
    pub max_processes: u32,
}

/// Exact wire/storage shape currently consumed by Desktop's sparse/GCP reader.
/// Receipt existence is a completion marker, not a geodetic accuracy result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SparseReceipt {
    pub job_id: Uuid,
    pub input_sha256: String,
    pub model_sha256: String,
    pub registered: usize,
    pub total: usize,
}

#[derive(Debug, Clone)]
pub struct PreparedProof {
    pub model_index: u32,
    pub sparse_sha256: String,
    pub model_sha256: String,
    pub registered: usize,
}

fn validate_scope(scope: &JobScope<'_>, limits: Limits) -> Result<(), Error> {
    let dataset = scope.dataset;
    if scope.id.is_nil()
        || !scope.input.is_absolute()
        || !scope.runs.is_absolute()
        || !(2..=4096).contains(&dataset.count)
        || dataset.bytes == 0
        || dataset.bytes > 8 << 30
        || !super::digest(&dataset.manifest_sha256)
        || !super::local_worker::valid_limits(limits)
        || limits.input_bytes < dataset.bytes
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// Complete an existing staged candidate using trusted host-issued proof.
/// Revalidates both source and job snapshots; never overwrites an existing receipt.
pub fn admit_prepared(
    scope: &JobScope<'_>,
    proof: &PreparedProof,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<SparseReceipt, Error> {
    validate_scope(scope, limits)?;
    #[cfg(windows)]
    {
        native::admit(scope, proof, limits, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (proof, cancel);
        Err(Error::Unsupported)
    }
}

/// Full staged-input -> sparse -> undistort -> persisted camera receipt.
/// Host must separately qualify the executable/dependency pack and enforce
/// filesystem/network isolation and aggregate scratch quotas before enabling.
pub fn prepare_staged(
    request: PrepareRequest<'_>,
    cancel: &AtomicBool,
    progress: impl FnMut(flight::Stage, u64, u64),
) -> Result<SparseReceipt, Error> {
    validate_scope(&request.scope, request.limits)?;
    if request.config.device != Device::Cpu
        || request.config.gpu_index.is_some()
        || request.config.image_count != request.scope.dataset.count
        || !(1..=32).contains(&request.max_processes)
    {
        return Err(Error::Invalid);
    }
    #[cfg(windows)]
    {
        native::prepare(request, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (request, cancel, progress);
        Err(Error::Unsupported)
    }
}

/// Load the exact persisted camera model for the existing GCP solver.
/// Neither a receipt nor camera reconstruction is a substitute for independent GCP.
pub fn reopen_for_gcp(
    scope: &JobScope<'_>,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<(SparseReceipt, Prepared), Error> {
    validate_scope(scope, limits)?;
    #[cfg(windows)]
    {
        native::reopen(scope, limits, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = cancel;
        Err(Error::Unsupported)
    }
}

/// Host-side GCP request bound to the exact receipt shown to the operator.
pub struct GcpRequest<'a> {
    pub model_sha256: &'a str,
    pub epsg: u16,
    pub vertical_datum: &'a str,
    pub marks: &'a [flight::GroundMark<'a>],
    pub policy: super::control_network::Policy,
}

#[derive(Debug)]
pub enum AlignmentError {
    Candidate(Error),
    ModelMismatch,
    Solver(flight::Error),
}

/// Reuse the existing metric GCP/independent-checkpoint solver; do not invent
/// Windows-specific alignment rules or automatically accept a camera model.
pub fn qualify_gcp_candidate(
    scope: &JobScope<'_>,
    request: GcpRequest<'_>,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<flight::QualifiedAlignment, AlignmentError> {
    validate_scope(scope, limits).map_err(AlignmentError::Candidate)?;
    #[cfg(windows)]
    {
        native::qualify(scope, request, limits, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (request, cancel);
        Err(AlignmentError::Candidate(Error::Unsupported))
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::photogrammetry::{images, ingest, windows_worker as worker};
    use std::{
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::PathBuf,
        sync::atomic::Ordering,
        time::Instant,
    };

    const RECEIPT: &str = "sparse-receipt.json";
    const MAX_RECEIPT: u64 = 4096;

    struct Deadline<'a> {
        start: Instant,
        limits: Limits,
        cancel: &'a AtomicBool,
    }
    impl<'a> Deadline<'a> {
        fn new(limits: Limits, cancel: &'a AtomicBool) -> Self {
            Self {
                start: Instant::now(),
                limits,
                cancel,
            }
        }
        fn check(&self) -> Result<(), Error> {
            if self.cancel.load(Ordering::Acquire) {
                Err(Error::Cancelled)
            } else if self.start.elapsed() >= self.limits.timeout {
                Err(Error::Timeout)
            } else {
                Ok(())
            }
        }
        fn remaining(&self) -> Result<Limits, Error> {
            self.check()?;
            let timeout = self
                .limits
                .timeout
                .checked_sub(self.start.elapsed())
                .filter(|d| !d.is_zero())
                .ok_or(Error::Timeout)?;
            Ok(Limits {
                timeout,
                ..self.limits
            })
        }
        fn checked<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
            self.check()?;
            result
        }
    }

    fn directories(scope: &JobScope<'_>) -> Result<(PathBuf, PathBuf), Error> {
        let source = scope.input.canonicalize()?;
        let runs = scope.runs.canonicalize()?;
        worker::plain_path(&source, scope.input, true)?;
        worker::plain_path(&runs, scope.runs, true)?;
        if source.starts_with(&runs) || runs.starts_with(&source) {
            return Err(Error::Invalid);
        }
        Ok((source, runs.join(scope.id.to_string())))
    }

    fn verify_input(root: &Path, dataset: &DatasetIdentity, d: &Deadline<'_>) -> Result<(), Error> {
        d.check()?;
        let mut stop = || d.check().is_err();
        d.checked(worker::check_input(
            root,
            dataset.count,
            dataset.bytes,
            &dataset.manifest_sha256,
            &mut stop,
        ))?;
        let mut bytes = 0u64;
        for i in 1..=dataset.count {
            d.check()?;
            let meta = worker::plain_path(
                root,
                &root.join("images").join(format!("image_{i:06}.jpg")),
                false,
            )?;
            bytes = bytes.checked_add(meta.len()).ok_or(Error::Limit)?;
        }
        if bytes != dataset.bytes {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn validate_receipt(r: &SparseReceipt, scope: &JobScope<'_>) -> Result<(), Error> {
        if r.job_id != scope.id
            || r.input_sha256 != scope.dataset.manifest_sha256
            || r.total != scope.dataset.count as usize
            || r.registered < 2
            || r.registered > r.total
            || r.registered * 100 < r.total * 95
            || !crate::photogrammetry::digest(&r.model_sha256)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn publish(root: &Path, receipt: &SparseReceipt, d: &Deadline<'_>) -> Result<(), Error> {
        d.check()?;
        let bytes = serde_json::to_vec(receipt).map_err(|_| Error::Invalid)?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_RECEIPT {
            return Err(Error::Limit);
        }
        // A hard link is a same-volume, no-clobber publication of fully flushed bytes.
        // Unsupported filesystems fail closed. Partial .tmp files are not receipts.
        let temporary = root.join(format!(".sparse-receipt-{}.tmp", Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            d.check()?;
            fs::hard_link(&temporary, root.join(RECEIPT))?;
            Ok::<(), Error>(())
        })();
        let _ = fs::remove_file(&temporary);
        result
    }

    fn open_root(root: &Path) -> Result<PathBuf, Error> {
        let canonical = root.canonicalize()?;
        worker::plain_path(&canonical, root, true)?;
        Ok(canonical)
    }

    fn verify_model(
        root: &Path,
        receipt: &SparseReceipt,
        d: &Deadline<'_>,
    ) -> Result<Prepared, Error> {
        let mut stop = || d.check().is_err();
        let checked = d.checked(worker::validate_prepared_output(
            root,
            receipt.total as u32,
            d.limits,
            &mut stop,
        ))?;
        if checked.views.len() != receipt.registered {
            return Err(Error::Invalid);
        }
        let model = flight::reopen_model(root, &receipt.model_sha256, receipt.registered, d.cancel)
            .map_err(|_| Error::Invalid);
        d.checked(model)
    }

    fn admit_with_deadline(
        scope: &JobScope<'_>,
        proof: &PreparedProof,
        d: &Deadline<'_>,
    ) -> Result<SparseReceipt, Error> {
        d.check()?;
        let (source, root) = directories(scope)?;
        let root = open_root(&root)?;
        let receipt = SparseReceipt {
            job_id: scope.id,
            input_sha256: scope.dataset.manifest_sha256.clone(),
            model_sha256: proof.model_sha256.clone(),
            registered: proof.registered,
            total: scope.dataset.count as usize,
        };
        validate_receipt(&receipt, scope)?;
        if !crate::photogrammetry::digest(&proof.sparse_sha256) {
            return Err(Error::Invalid);
        }
        match fs::symlink_metadata(root.join(RECEIPT)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Error::Invalid),
        }
        verify_input(&source, scope.dataset, d)?;
        verify_input(&root, scope.dataset, d)?;
        let fingerprint = d.checked(worker::sparse_model_fingerprint(
            &root,
            proof.model_index,
            d.limits.max_file_bytes,
            || d.check().is_err(),
        ))?;
        if fingerprint != proof.sparse_sha256 {
            return Err(Error::Invalid);
        }
        verify_model(&root, &receipt, d)?;
        verify_input(&source, scope.dataset, d)?;
        verify_input(&root, scope.dataset, d)?;
        let fingerprint = d.checked(worker::sparse_model_fingerprint(
            &root,
            proof.model_index,
            d.limits.max_file_bytes,
            || d.check().is_err(),
        ))?;
        if fingerprint != proof.sparse_sha256 {
            return Err(Error::Invalid);
        }
        publish(&root, &receipt, d)?;
        Ok(receipt)
    }

    pub(super) fn admit(
        scope: &JobScope<'_>,
        proof: &PreparedProof,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> Result<SparseReceipt, Error> {
        admit_with_deadline(scope, proof, &Deadline::new(limits, cancel))
    }

    pub(super) fn prepare(
        request: PrepareRequest<'_>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(flight::Stage, u64, u64),
    ) -> Result<SparseReceipt, Error> {
        let d = Deadline::new(request.limits, cancel);
        d.check()?;
        let (source, root) = directories(&request.scope)?;
        let dataset = request.scope.dataset;
        match fs::symlink_metadata(&root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Error::Invalid),
        }
        let binary =
            crate::photogrammetry::local_worker::verify(request.pack).map_err(Error::Pack)?;
        if binary.starts_with(&source) || binary.starts_with(root.parent().ok_or(Error::Invalid)?) {
            return Err(Error::Invalid);
        }
        verify_input(&source, dataset, &d)?;
        let paths: Vec<_> = (1..=dataset.count)
            .map(|i| source.join("images").join(format!("image_{i:06}.jpg")))
            .collect();
        progress(flight::Stage::Import, 0, dataset.bytes);
        let staged = ingest::stage_jpeg_controlled(
            &root,
            &paths,
            ingest::Policy {
                max_files: dataset.count as usize,
                max_file_bytes: (128 << 20).min(request.limits.max_file_bytes),
                max_total_bytes: dataset.bytes,
                header: images::Limits {
                    max_header_bytes: 1 << 20,
                    max_side: 32768,
                    max_pixels: 80_000_000,
                },
            },
            || d.check().is_err(),
            |_, bytes| progress(flight::Stage::Import, bytes, dataset.bytes),
        )
        .map_err(|_| Error::Invalid);
        d.checked(staged)?;
        let root = open_root(&root)?;
        verify_input(&root, dataset, &d)?;
        progress(flight::Stage::Sparse, 0, 0);
        d.checked(worker::sparse_candidate(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            request.max_processes,
            || d.check().is_err(),
        ))?;
        let index = flight::model_index(&root).map_err(|_| Error::Invalid)?;
        let sparse_sha256 = d.checked(worker::sparse_model_fingerprint(
            &root,
            index,
            request.limits.max_file_bytes,
            || d.check().is_err(),
        ))?;
        progress(flight::Stage::Undistort, 0, 0);
        let candidate = d.checked(worker::prepare_ortho_candidate(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            index,
            &sparse_sha256,
            request.max_processes,
            cancel,
        ))?;
        let proof = PreparedProof {
            model_index: index,
            sparse_sha256,
            model_sha256: candidate.model_sha256,
            registered: candidate.registered,
        };
        let receipt = admit_with_deadline(&request.scope, &proof, &d)?;
        progress(
            flight::Stage::AwaitAlignment,
            receipt.registered as u64,
            receipt.total as u64,
        );
        Ok(receipt)
    }

    pub(super) fn reopen(
        scope: &JobScope<'_>,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> Result<(SparseReceipt, Prepared), Error> {
        reopen_with_deadline(scope, &Deadline::new(limits, cancel))
    }

    fn reopen_with_deadline(
        scope: &JobScope<'_>,
        d: &Deadline<'_>,
    ) -> Result<(SparseReceipt, Prepared), Error> {
        d.check()?;
        let (source, root) = directories(scope)?;
        let root = open_root(&root)?;
        let path = root.join(RECEIPT);
        let meta = worker::plain_path(&root, &path, false)?;
        if meta.len() == 0 || meta.len() > MAX_RECEIPT {
            return Err(Error::Limit);
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_RECEIPT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len() {
            return Err(Error::Invalid);
        }
        let receipt: SparseReceipt = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        validate_receipt(&receipt, scope)?;
        verify_input(&source, scope.dataset, d)?;
        verify_input(&root, scope.dataset, d)?;
        let model = verify_model(&root, &receipt, d)?;
        d.check()?;
        Ok((receipt, model))
    }

    pub(super) fn qualify(
        scope: &JobScope<'_>,
        request: GcpRequest<'_>,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> Result<flight::QualifiedAlignment, AlignmentError> {
        let d = Deadline::new(limits, cancel);
        let (receipt, _) = reopen_with_deadline(scope, &d).map_err(AlignmentError::Candidate)?;
        if receipt.model_sha256 != request.model_sha256 {
            return Err(AlignmentError::ModelMismatch);
        }
        let (_, root) = directories(scope).map_err(AlignmentError::Candidate)?;
        let root = open_root(&root).map_err(AlignmentError::Candidate)?;
        let aligned = flight::qualify_saved_model(
            &root,
            &receipt.model_sha256,
            receipt.registered,
            request.epsg,
            request.vertical_datum,
            request.marks,
            request.policy,
            cancel,
        );
        d.check().map_err(AlignmentError::Candidate)?;
        aligned.map_err(AlignmentError::Solver)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::photogrammetry::{images, ingest};
        use std::time::Duration;

        struct Temp(PathBuf);
        impl Temp {
            fn new() -> Self {
                let path = std::env::temp_dir().join(format!("ovg-win-job-{}", Uuid::new_v4()));
                fs::create_dir(&path).unwrap();
                Self(path.canonicalize().unwrap())
            }
        }
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        fn limits() -> Limits {
            Limits {
                timeout: Duration::from_secs(20),
                address_space_bytes: 1 << 30,
                max_file_bytes: 1 << 20,
                input_bytes: 1 << 20,
            }
        }

        #[test]
        fn admits_exact_model_once_and_reopens_for_gcp() {
            let temp = Temp::new();
            let source = temp.0.join("photogrammetry-input");
            let runs = temp.0.join("photogrammetry-reconstruction");
            fs::create_dir(&runs).unwrap();
            let id = Uuid::new_v4();
            let root = runs.join(id.to_string());
            let jpeg = crate::photogrammetry::jpeg::tests::fixture();
            let inputs = [temp.0.join("a.jpg"), temp.0.join("b.jpg")];
            for p in &inputs {
                fs::write(p, &jpeg).unwrap();
            }
            let policy = ingest::Policy {
                max_files: 2,
                max_file_bytes: 4096,
                max_total_bytes: 8192,
                header: images::Limits {
                    max_header_bytes: 4096,
                    max_side: 32,
                    max_pixels: 1024,
                },
            };
            ingest::stage_jpeg(&source, &inputs, policy).unwrap();
            ingest::stage_jpeg(&root, &inputs, policy).unwrap();
            let dataset = DatasetIdentity {
                manifest_sha256: ingest::verify_staged(&source, 2, 2 * jpeg.len() as u64, || false)
                    .unwrap(),
                count: 2,
                bytes: 2 * jpeg.len() as u64,
            };
            let scope = JobScope {
                input: &source,
                runs: &runs,
                id,
                dataset: &dataset,
            };
            for dir in ["sparse/0", "dense/sparse", "dense/images", "model-text"] {
                fs::create_dir_all(root.join(dir)).unwrap();
            }
            for name in ["cameras.bin", "images.bin", "points3D.bin"] {
                fs::write(root.join("sparse/0").join(name), b"fixture").unwrap();
                fs::write(root.join("dense/sparse").join(name), b"fixture").unwrap();
            }
            for name in ["image_000001.jpg", "image_000002.jpg"] {
                fs::write(root.join("dense/images").join(name), &jpeg).unwrap();
            }
            fs::write(
                root.join("model-text/cameras.txt"),
                "1 PINHOLE 2 2 0.5 0.5 0.25 0.25\n",
            )
            .unwrap();
            fs::write(
                root.join("model-text/images.txt"),
                "1 1 0 0 0 0 0 0 1 image_000001.jpg\n\n2 1 0 0 0 -1 0 0 1 image_000002.jpg\n\n",
            )
            .unwrap();
            fs::write(root.join("model-text/points3D.txt"), "# fixture\n").unwrap();
            let cancel = AtomicBool::new(false);
            let model =
                worker::validate_prepared_output(&root, 2, limits(), &mut || false).unwrap();
            let proof = PreparedProof {
                model_index: 0,
                sparse_sha256: worker::sparse_model_fingerprint(&root, 0, 1 << 20, || false)
                    .unwrap(),
                model_sha256: flight::model_digest(&root, &model.views, &cancel).unwrap(),
                registered: 2,
            };
            let wrong = PreparedProof {
                model_sha256: "0".repeat(64),
                ..proof.clone()
            };
            assert!(admit_prepared(&scope, &wrong, limits(), &cancel).is_err());
            assert!(!root.join(RECEIPT).exists());
            cancel.store(true, Ordering::Release);
            assert!(matches!(
                admit_prepared(&scope, &proof, limits(), &cancel),
                Err(Error::Cancelled)
            ));
            cancel.store(false, Ordering::Release);
            let r = admit_prepared(&scope, &proof, limits(), &cancel).unwrap();
            assert_eq!(r.registered, 2);
            assert!(admit_prepared(&scope, &proof, limits(), &cancel).is_err());
            let (loaded, cameras) = reopen_for_gcp(&scope, limits(), &cancel).unwrap();
            assert_eq!(r, loaded);
            assert_eq!(cameras.views.len(), 2);

            // Synthetic controls/checkpoints exercise the actual persisted-model solver.
            // These are deliberately not real ground-truth accuracy measurements.
            let pts = [
                [0., 0., 10.],
                [2., 0., 10.],
                [0., 2., 10.],
                [2., 2., 11.],
                [1., 1., 12.],
                [3., 1., 10.],
                [1., 3., 11.],
            ];
            let observations: Vec<Vec<flight::ImageMark>> = pts
                .iter()
                .map(|p| {
                    [0., 1.]
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| flight::ImageMark {
                            view_id: (i + 1) as u32,
                            pixel: [0.25 + 0.5 * (p[0] - c) / p[2], 0.25 + 0.5 * p[1] / p[2]],
                            sigma_px: 0.1,
                        })
                        .collect()
                })
                .collect();
            let names = ["c1", "c2", "c3", "c4", "q1", "q2", "q3"];
            let mut marks: Vec<_> = pts
                .iter()
                .enumerate()
                .map(|(i, p)| flight::GroundMark {
                    id: names[i],
                    role: if i < 4 {
                        crate::photogrammetry::control_network::Role::Control
                    } else {
                        crate::photogrammetry::control_network::Role::Checkpoint
                    },
                    target: [500000. + 2. * p[0], 1200000. + 2. * p[1], 100. + 2. * p[2]],
                    sigma_m: 0.02,
                    images: &observations[i],
                })
                .collect();
            let policy = crate::photogrammetry::control_network::Policy {
                triangulation: crate::photogrammetry::gcp::Policy {
                    min_views: 2,
                    min_angle_deg: 1.,
                    max_error_px: 0.5,
                    max_hypotheses: 10,
                },
                min_controls: 4,
                min_checks: 3,
                max_control_residual_m: 0.05,
                max_xy_rmse_m: 0.05,
                max_z_rmse_m: 0.05,
                max_check_3d_m: 0.1,
                max_trials: 128,
            };
            let mismatch = "1".repeat(64);
            assert!(matches!(
                qualify_gcp_candidate(
                    &scope,
                    GcpRequest {
                        model_sha256: &mismatch,
                        epsg: 32648,
                        vertical_datum: "WGS84 ellipsoidal",
                        marks: &marks,
                        policy,
                    },
                    limits(),
                    &cancel
                ),
                Err(AlignmentError::ModelMismatch)
            ));
            let aligned = qualify_gcp_candidate(
                &scope,
                GcpRequest {
                    model_sha256: &r.model_sha256,
                    epsg: 32648,
                    vertical_datum: "WGS84 ellipsoidal",
                    marks: &marks,
                    policy,
                },
                limits(),
                &cancel,
            )
            .unwrap();
            assert!(aligned.report.passed);
            assert_eq!(aligned.report.check.count, 3);
            marks[6].target[2] += 1.;
            assert!(matches!(
                qualify_gcp_candidate(
                    &scope,
                    GcpRequest {
                        model_sha256: &r.model_sha256,
                        epsg: 32648,
                        vertical_datum: "WGS84 ellipsoidal",
                        marks: &marks,
                        policy,
                    },
                    limits(),
                    &cancel
                ),
                Err(AlignmentError::Solver(flight::Error::Checkpoint))
            ));

            // Synthetic fused cloud only: exercises actual host snapshot, receipt,
            // GCP-bound DSM/DTM production and tamper rejection, not real CUDA.
            use crate::photogrammetry::{cloud_dsm, fused_ply, ortho, pmf, windows_dense};
            let dense_proof =
                windows_dense::inspect_snapshot(&scope, limits(), 1 << 20, &cancel).unwrap();
            let dense_root = temp.0.join("dense-worker");
            windows_dense::stage_snapshot(
                &scope,
                &dense_proof,
                &dense_root,
                limits(),
                1 << 20,
                &cancel,
            )
            .unwrap();
            let cloud = dense_root.join("dense/fused.ply");
            let mut points = Vec::<[f32; 3]>::new();
            // The GCP fixture maps p to [500000,1200000,100]+2*p.
            for y in 0..9 {
                for x in 0..9 {
                    points.push([(x as f32 + 0.5) / 2., (y as f32 + 0.5) / 2., 5.]);
                    if (3..6).contains(&x) && (3..6).contains(&y) {
                        points.push([(x as f32 + 0.5) / 2., (y as f32 + 0.5) / 2., 8.]);
                    }
                }
            }
            let mut ply=format!("ply\nformat binary_little_endian 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",points.len()).into_bytes();
            for point in &points {
                for v in point {
                    ply.extend(v.to_le_bytes());
                }
                ply.extend([0, 0, 0]);
            }
            fs::write(&cloud, &ply).unwrap();
            let cloud_policy = fused_ply::Policy {
                max_points: 1000,
                max_bytes: 1 << 20,
                max_abs_coordinate: 100.,
            };
            let summary = fused_ply::verify(ply.as_slice(), cloud_policy, || false).unwrap();
            let dense = windows_dense::DenseReceipt {
                sparse_id: scope.id,
                model_sha256: dense_proof.model_sha256.clone(),
                snapshot_sha256: dense_proof.snapshot_sha256.clone(),
                provider_sha256: "f".repeat(64),
                gpu_uuid: "GPU-12345678-1234-1234-1234-123456789abc".into(),
                cloud_sha256: flight::cloud_fingerprint(&cloud, 1 << 20, &cancel).unwrap(),
                cloud_bytes: ply.len() as u64,
                points: summary.count,
                min: summary.min,
                max: summary.max,
                normals: summary.normals,
            };
            fs::write(
                dense_root.join("dense-receipt.json"),
                serde_json::to_vec(&dense).unwrap(),
            )
            .unwrap();
            let grid = ortho::Grid {
                origin_x: 500000.,
                origin_y: 1200009.,
                gsd: 1.,
                width: 9,
                height: 9,
            };
            let surface = cloud_dsm::Policy {
                cloud: cloud_policy,
                min_points: 1,
                min_coverage: 1.,
                max_work_bytes: 1 << 20,
                min_z: 0.,
                max_z: 1000.,
            };
            let ground = pmf::Policy {
                max_radius: 4,
                initial_threshold_m: 0.2,
                slope: 0.1,
                max_threshold_m: 1.,
                max_work_bytes: 1 << 20,
                max_cell_passes: 10000,
            };
            let build =
                |output: &Path, receipt: &windows_dense::DenseReceipt, ground: pmf::Policy| {
                    windows_dense::build_surfaces(
                        windows_dense::SurfaceRequest {
                            scope: &scope,
                            proof: &dense_proof,
                            dense: receipt,
                            alignment: &aligned,
                            worker: &dense_root,
                            output,
                            grid,
                            dsm_policy: surface,
                            dtm_policy: surface,
                            ground,
                            limits: limits(),
                            budget: crate::photogrammetry::Budget {
                                host_bytes: 1 << 30,
                                device_bytes: 0,
                                scratch_bytes: 1 << 20,
                                threads: 2,
                            },
                        },
                        &cancel,
                    )
                };
            let output = temp.0.join("terrain");
            let result = build(&output, &dense, ground).unwrap();
            assert_eq!(result.epsg, 32648);
            assert_eq!(result.dsm.covered, 81);
            assert_eq!(result.dtm.covered, 81);
            assert!(output.join("surface-receipt.json").is_file());

            // Actual JPEG decoding and native output bytes on the synthetic
            // camera/GCP/PLY fixture. This is not a surveyed-flight accuracy test.
            use crate::photogrammetry::{jpeg_source, pipeline, tiles, windows_export};
            let export_policy = windows_export::Policy {
                render: pipeline::Policy {
                    tiles: tiles::Policy {
                        min_side: 1,
                        max_side: 4,
                        halo_px: 0,
                        bytes_per_pixel: 64,
                        max_working_bytes: 1 << 20,
                        max_tiles: 128,
                        max_depth: 8,
                    },
                    source_bytes: 1 << 20,
                    tile_bytes: 1 << 20,
                    max_samples: 100000,
                    output_bytes: 1 << 20,
                },
                images: jpeg_source::Policy {
                    max_compressed_bytes: 4096,
                    max_decode_bytes: 4096,
                    cache_bytes: 4096,
                    header: images::Limits {
                        max_header_bytes: 4096,
                        max_side: 32,
                        max_pixels: 1024,
                    },
                },
                min_ortho_coverage: 1.,
                max_file_bytes: 1 << 20,
                max_total_bytes: 4 << 20,
                max_vertices: 81,
                max_triangles: 128,
                max_edge_z: 10.,
                include_3d_tiles: true,
                texture: true,
                lod: Some(windows_export::LodPolicy {
                    steps: 2,
                    first_cell_m: 2.,
                    max_displacement_m: 4.,
                    max_uv_delta: 0.5,
                    max_work_bytes: 1 << 20,
                }),
                las_scale_m: Some(0.001),
            };
            let export = |dest: &Path,
                          surface: &windows_dense::SurfaceReceipt,
                          policy: windows_export::Policy| {
                windows_export::run(
                    windows_export::Request {
                        scope: &scope,
                        proof: &dense_proof,
                        dense: &dense,
                        alignment: &aligned,
                        worker: &dense_root,
                        surface_dir: &output,
                        surface,
                        output: dest,
                        cloud_policy,
                        limits: limits(),
                        budget: crate::photogrammetry::Budget {
                            host_bytes: 1 << 30,
                            device_bytes: 0,
                            scratch_bytes: 8 << 20,
                            threads: 2,
                        },
                        policy,
                    },
                    &cancel,
                    |_, _, _| {},
                )
            };
            let delivery = temp.0.join("delivery");
            let exported = export(&delivery, &result, export_policy).unwrap();
            assert!(exported.textured);
            assert_eq!(exported.las_points, Some(dense.points));
            assert_eq!(exported.las_scale_m, Some(0.001));
            assert!(
                exported.lod_levels >= 2,
                "safe reduction must produce a coarser level: {}",
                exported.lod_levels
            );
            println!(
                "texture and LOD fixture: {} levels, {} LAS points",
                exported.lod_levels,
                exported.las_points.unwrap()
            );
            assert_eq!(exported.artifacts.len(), 8 + exported.lod_levels);
            assert_eq!(exported.ortho_covered, 81);
            assert_eq!(exported.mesh_triangles, 128);
            assert_eq!(exported.epsg, 32648);
            assert_eq!(exported.vertical_datum, "WGS84 ellipsoidal");
            let ortho_bytes = fs::read(delivery.join("orthomosaic.tif")).unwrap();
            assert_eq!(ortho_bytes.len(), 304 + 81 * 4);
            for pixel in ortho_bytes[304..].chunks_exact(4) {
                assert_eq!(pixel[3], 255);
                for (a, b) in pixel[..3].iter().zip([100u8, 120, 140]) {
                    assert!(a.abs_diff(b) <= 3);
                }
            }
            for name in ["dsm.tif", "dtm.tif"] {
                let data = fs::read(delivery.join(name)).unwrap();
                assert_eq!(&data[..8], b"II\x2a\0\x08\0\0\0");
                assert_eq!(data.len(), 296 + 81 * 4);
                assert_eq!(
                    u16::from_le_bytes(data[286..288].try_into().unwrap()),
                    32648
                );
            }
            let mesh = fs::read(delivery.join("terrain.glb")).unwrap();
            assert_eq!(&mesh[..4], b"glTF");
            let glb_doc = |bytes: &[u8]| {
                let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
                serde_json::from_slice::<serde_json::Value>(&bytes[20..20 + size]).unwrap()
            };
            let doc = glb_doc(&mesh);
            assert_eq!(doc["images"][0]["mimeType"], "image/png");
            assert_eq!(doc["materials"][0]["alphaMode"], "MASK");
            let manifest: crate::photogrammetry::mesh_lod::Manifest =
                serde_json::from_slice(&fs::read(delivery.join("lod/mesh-lod.json")).unwrap())
                    .unwrap();
            assert_eq!(manifest.levels.len(), exported.lod_levels);
            assert_eq!(
                manifest.levels[0].sha256,
                crate::photogrammetry::disk_store::hash(&mesh)
            );
            for level in &manifest.levels {
                let bytes = fs::read(delivery.join("lod/objects").join(&level.sha256)).unwrap();
                assert_eq!(
                    crate::photogrammetry::disk_store::hash(&bytes),
                    level.sha256
                );
                assert_eq!(glb_doc(&bytes)["materials"][0]["alphaMode"], "MASK");
            }
            let las = fs::read(delivery.join("cloud.las")).unwrap();
            assert_eq!(&las[..4], b"LASF");
            assert_eq!(las.len() as u64, 321 + 26 * dense.points);
            assert_eq!(
                u32::from_le_bytes(las[107..111].try_into().unwrap()) as u64,
                dense.points
            );
            let x = i32::from_le_bytes(las[321..325].try_into().unwrap());
            let y = i32::from_le_bytes(las[325..329].try_into().unwrap());
            assert_eq!(x, 500);
            assert_eq!(y, -8500);
            assert_eq!(las[321 + 14], 9);
            assert_eq!(las[321 + 15], 1);

            let tileset: serde_json::Value =
                serde_json::from_slice(&fs::read(delivery.join("tileset.json")).unwrap()).unwrap();
            let uri = tileset["root"]["children"][0]["content"]["uri"]
                .as_str()
                .unwrap();
            assert!(delivery.join(uri).is_file());
            assert_eq!(
                glb_doc(&fs::read(delivery.join(uri)).unwrap())["materials"][0]["alphaMode"],
                "MASK"
            );
            assert!(delivery.join("export-receipt.json").is_file());
            assert!(!delivery.join(".ortho-work").exists());
            assert!(export(&delivery, &result, export_policy).is_err());
            let mut wrong = result.clone();
            wrong.vertical_datum = "orthometric".into();
            let denied = temp.0.join("denied-export");
            assert!(export(&denied, &wrong, export_policy).is_err());
            assert!(!denied.exists());
            let mut bad = fs::read(output.join("dtm.raw")).unwrap();
            bad[0] ^= 1;
            fs::write(output.join("dtm.raw"), &bad).unwrap();
            let denied = temp.0.join("tampered-export");
            assert!(export(&denied, &result, export_policy).is_err());
            assert!(!denied.exists());
            bad[0] ^= 1;
            fs::write(output.join("dtm.raw"), &bad).unwrap();

            let values = |name: &str| {
                fs::read(output.join(name))
                    .unwrap()
                    .chunks_exact(4)
                    .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                    .collect::<Vec<_>>()
            };
            let dsm = values("dsm.raw");
            let dtm = values("dtm.raw");
            assert!((dsm[40] - 116.).abs() < 0.001);
            assert!((dtm[40] - 110.).abs() < 0.001);
            assert_ne!(result.dsm.sha256, result.dtm.sha256);
            assert!(build(&output, &dense, ground).is_err());
            let wrong = windows_dense::DenseReceipt {
                model_sha256: "0".repeat(64),
                ..dense.clone()
            };
            let denied = temp.0.join("wrong-model");
            assert!(build(&denied, &wrong, ground).is_err());
            assert!(!denied.exists());
            let failed = temp.0.join("failed-dtm");
            assert!(build(
                &failed,
                &dense,
                pmf::Policy {
                    max_radius: 0,
                    ..ground
                }
            )
            .is_err());
            assert!(!failed.join("surface-receipt.json").exists());
            let mut tampered = ply.clone();
            *tampered.last_mut().unwrap() = 1;
            fs::write(&cloud, tampered).unwrap();
            let denied = temp.0.join("changed-cloud");
            assert!(build(&denied, &dense, ground).is_err());
            assert!(!denied.exists());

            // Desktop receives the same five receipt fields (no new capability claims).
            let raw: serde_json::Value =
                serde_json::from_slice(&fs::read(root.join(RECEIPT)).unwrap()).unwrap();
            assert_eq!(raw.as_object().unwrap().len(), 5);
            fs::write(root.join("model-text/points3D.txt"), "# changed\n").unwrap();
            assert!(reopen_for_gcp(&scope, limits(), &cancel).is_err());
        }
    }
}
