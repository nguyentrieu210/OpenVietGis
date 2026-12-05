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
    /// Existing immutable project input (copied images or reference catalog + manifest).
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

/// Import a user-selected, already prepared reconstruction. Never launches
/// a provider or grants Windows execution capability. The selected receipt
/// binds file integrity to the project's exact ordered JPEG manifest, not
/// provenance, survey accuracy, or an assertion that COLMAP really ran.
/// Imported work is stored as a new immutable job with a provenance marker.
pub fn import_prepared(
    scope: &JobScope<'_>,
    selected: &Path,
    limits: Limits,
    max_copy_bytes: u64,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<SparseReceipt, Error> {
    validate_scope(scope, limits)?;
    if !selected.is_absolute() || max_copy_bytes < scope.dataset.bytes || max_copy_bytes > 16 << 30
    {
        return Err(Error::Invalid);
    }
    #[cfg(windows)]
    {
        native::import_prepared(scope, selected, limits, max_copy_bytes, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (selected, cancel, progress);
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
    prepare_staged_profile(request, None, cancel, progress)
}
pub fn prepare_staged_profile(
    request: PrepareRequest<'_>,
    profile: Option<&colmap::QualityProfile>,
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
        native::prepare(request, profile, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (request, profile, cancel, progress);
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

    /// Project source may be referenced, but worker outputs must always contain
    /// a private verified snapshot. Never grant the worker access to original paths.
    fn verify_source_input(
        root: &Path,
        dataset: &DatasetIdentity,
        d: &Deadline<'_>,
    ) -> Result<Vec<PathBuf>, Error> {
        d.check()?;
        let paths = ingest::verify_referenced(
            root,
            dataset.count,
            dataset.bytes,
            &dataset.manifest_sha256,
            || d.check().is_err(),
        )
        .map_err(|e| {
            eprintln!("Referenced input validation: {e:?}");
            Error::SourceChanged
        });
        if let Some(paths) = d.checked(paths)? {
            return Ok(paths);
        }
        verify_input(root, dataset, d)?;
        Ok((1..=dataset.count)
            .map(|i| root.join("images").join(format!("image_{i:06}.jpg")))
            .collect())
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
        verify_source_input(&source, scope.dataset, d)?;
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
        verify_source_input(&source, scope.dataset, d)?;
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

    fn read_receipt(root: &Path) -> Result<SparseReceipt, Error> {
        let path = root.join(RECEIPT);
        let m = worker::plain_path(root, &path, false)?;
        if m.len() == 0 || m.len() > MAX_RECEIPT {
            return Err(Error::Limit);
        }
        let mut b = Vec::new();
        File::open(path)?
            .take(MAX_RECEIPT + 1)
            .read_to_end(&mut b)?;
        if b.len() as u64 != m.len() {
            return Err(Error::Invalid);
        }
        serde_json::from_slice(&b).map_err(|_| Error::Invalid)
    }

    struct CopyFile {
        rel: PathBuf,
        bytes: u64,
        sha: String,
    }
    struct ImportStage {
        path: PathBuf,
        committed: bool,
    }
    impl Drop for ImportStage {
        fn drop(&mut self) {
            // Created exclusively by this importer, never passed to external
            // programs and never follows imported directory entries.
            if !self.committed {
                let _ = fs::remove_dir_all(&self.path);
            }
        }
    }
    fn fingerprint_file(
        root: &Path,
        rel: &Path,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<CopyFile, Error> {
        use sha2::{Digest, Sha256};
        let path = root.join(rel);
        let m = worker::plain_path(root, &path, false)?;
        if m.len() == 0 || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut f = File::open(path)?;
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut b = [0u8; 65536];
        loop {
            d.check()?;
            let k = f.read(&mut b)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > m.len() {
                return Err(Error::Invalid);
            }
            h.update(&b[..k]);
        }
        if n != m.len() {
            return Err(Error::Invalid);
        }
        Ok(CopyFile {
            rel: rel.to_owned(),
            bytes: n,
            sha: format!("{:x}", h.finalize()),
        })
    }
    fn flat_files(
        root: &Path,
        relative: &Path,
        allowed: &[&str],
        cap: usize,
        d: &Deadline<'_>,
    ) -> Result<Vec<PathBuf>, Error> {
        worker::plain_path(root, &root.join(relative), true)?;
        let mut out = Vec::new();
        for e in fs::read_dir(root.join(relative))? {
            d.check()?;
            let e = e?;
            if out.len() >= cap {
                return Err(Error::Limit);
            }
            let name = e.file_name();
            let name = name.to_str().ok_or(Error::Invalid)?;
            if !allowed.contains(&name) {
                return Err(Error::Invalid);
            }
            worker::plain_path(root, &e.path(), false)?;
            out.push(relative.join(name));
        }
        out.sort();
        Ok(out)
    }
    fn copy_file(
        root: &Path,
        stage: &Path,
        e: &CopyFile,
        d: &Deadline<'_>,
        copied: &mut u64,
        total: u64,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        let p = root.join(&e.rel);
        if worker::plain_path(root, &p, false)?.len() != e.bytes {
            return Err(Error::Invalid);
        }
        let mut f = File::open(p)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(stage.join(&e.rel))?;
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut b = [0u8; 65536];
        loop {
            d.check()?;
            let k = f.read(&mut b)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > e.bytes {
                return Err(Error::Invalid);
            }
            h.update(&b[..k]);
            out.write_all(&b[..k])?;
            *copied = copied.checked_add(k as u64).ok_or(Error::Limit)?;
            progress(*copied, total);
        }
        if n != e.bytes || format!("{:x}", h.finalize()) != e.sha {
            return Err(Error::Invalid);
        }
        out.sync_all()?;
        Ok(())
    }
    pub(super) fn import_prepared(
        scope: &JobScope<'_>,
        selected: &Path,
        limits: Limits,
        max_copy_bytes: u64,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<SparseReceipt, Error> {
        let d = Deadline::new(limits, cancel);
        d.check()?;
        let (input, dest) = directories(scope)?;
        let source = open_root(selected)?;
        let runs = dest.parent().ok_or(Error::Invalid)?;
        if source.starts_with(&input)
            || input.starts_with(&source)
            || source.starts_with(runs)
            || runs.starts_with(&source)
        {
            return Err(Error::Invalid);
        }
        match fs::symlink_metadata(&dest) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Error::Invalid),
        }
        verify_source_input(&input, scope.dataset, &d)?;
        let original = read_receipt(&source)?;
        if original.job_id.is_nil()
            || original.input_sha256 != scope.dataset.manifest_sha256
            || original.total != scope.dataset.count as usize
            || original.registered < 2
            || original.registered > original.total
            || original.registered * 100 < original.total * 95
            || !super::super::digest(&original.model_sha256)
        {
            return Err(Error::Invalid);
        }
        verify_input(&source, scope.dataset, &d)?;
        let index = flight::model_index(&source).map_err(|_| Error::Invalid)?;
        let sparse =
            worker::sparse_model_fingerprint(&source, index, limits.max_file_bytes, || {
                d.check().is_err()
            })?;
        let model = verify_model(&source, &original, &d)?;
        let mut files = vec![PathBuf::from("input-manifest.json")];
        for i in 1..=scope.dataset.count {
            files.push(PathBuf::from(format!("images/image_{i:06}.jpg")));
        }
        // Copy only known camera/model/image files; ignore generated scripts,
        // database, stereo cache, external paths and any executables.
        files.extend(flat_files(
            &source,
            &PathBuf::from(format!("sparse/{index}")),
            &[
                "cameras.bin",
                "images.bin",
                "points3D.bin",
                "rigs.bin",
                "frames.bin",
                "project.ini",
            ],
            6,
            &d,
        )?);
        files.extend(flat_files(
            &source,
            Path::new("dense/sparse"),
            &[
                "cameras.bin",
                "images.bin",
                "points3D.bin",
                "rigs.bin",
                "frames.bin",
            ],
            5,
            &d,
        )?);
        files.extend(flat_files(
            &source,
            Path::new("model-text"),
            &[
                "cameras.txt",
                "images.txt",
                "points3D.txt",
                "rigs.txt",
                "frames.txt",
            ],
            5,
            &d,
        )?);
        for v in &model.views {
            if !super::super::colmap_model::safe_name(&v.name) {
                return Err(Error::Invalid);
            }
            files.push(PathBuf::from("dense/images").join(&v.name));
        }
        drop(model);
        let mut total = 0u64;
        let mut inventory = Vec::with_capacity(files.len());
        for rel in files {
            let item = fingerprint_file(
                &source,
                &rel,
                limits.max_file_bytes.min(max_copy_bytes - total),
                &d,
            )?;
            total = total
                .checked_add(item.bytes)
                .filter(|n| *n <= max_copy_bytes)
                .ok_or(Error::Limit)?;
            inventory.push(item);
        }
        let stage = runs.join(format!(".import-{}", Uuid::new_v4()));
        fs::create_dir(&stage)?;
        let mut stage = ImportStage {
            path: stage,
            committed: false,
        };
        for rel in [
            "images",
            "sparse",
            "dense",
            "dense/images",
            "dense/sparse",
            "model-text",
        ] {
            fs::create_dir(stage.path.join(rel))?;
        }
        fs::create_dir(stage.path.join("sparse").join(index.to_string()))?;
        let mut copied = 0u64;
        progress(0, total);
        for e in &inventory {
            copy_file(
                &source,
                &stage.path,
                e,
                &d,
                &mut copied,
                total,
                &mut progress,
            )?;
        }
        if copied != total {
            return Err(Error::Invalid);
        }
        let root = open_root(&stage.path)?;
        verify_input(&root, scope.dataset, &d)?;
        if worker::sparse_model_fingerprint(&root, index, limits.max_file_bytes, || {
            d.check().is_err()
        })? != sparse
        {
            return Err(Error::Invalid);
        }
        let receipt = SparseReceipt {
            job_id: scope.id,
            ..original.clone()
        };
        validate_receipt(&receipt, scope)?;
        verify_model(&root, &receipt, &d)?;
        verify_source_input(&input, scope.dataset, &d)?;
        // External bytes are not trusted evidence of provider qualification.
        let provenance = serde_json::json!({"version":1,"kind":"imported_prepared_model",
            "source_job_id":original.job_id,"model_sha256":receipt.model_sha256,
            "input_sha256":receipt.input_sha256,"sparse_sha256":sparse,
            "provider_execution_verified":false});
        let mut p = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join("import-provenance.json"))?;
        p.write_all(&serde_json::to_vec(&provenance).map_err(|_| Error::Invalid)?)?;
        p.sync_all()?;
        drop(p);
        progress(total, total);
        d.check()?;
        publish(&root, &receipt, &d)?;
        d.check()?;
        // Windows rename refuses an existing destination. No usable job is
        // exposed until all checks and receipt writes have completed.
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(Error::Invalid);
        }
        fs::rename(&stage.path, &dest)?;
        stage.committed = true;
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

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct DirectReceipt {
        version: u32,
        input_sha256: String,
        count: u32,
        bytes: u64,
    }

    fn prepare_direct(
        request: PrepareRequest<'_>,
        profile: &colmap::QualityProfile,
        cancel: &AtomicBool,
        mut progress: impl FnMut(flight::Stage, u64, u64),
    ) -> Result<SparseReceipt, Error> {
        use super::super::{windows_input_view::ReadOnlyView, windows_sandbox::Container};
        let d = Deadline::new(request.limits, cancel);
        let (source, root) = directories(&request.scope)?;
        let dataset = request.scope.dataset;
        d.check()?;
        if fs::symlink_metadata(&root).is_ok() {
            return Err(Error::Invalid);
        }
        let binary =
            crate::photogrammetry::local_worker::verify(request.pack).map_err(Error::Pack)?;
        if binary.starts_with(&source) || binary.starts_with(root.parent().ok_or(Error::Invalid)?) {
            return Err(Error::Invalid);
        }
        fs::create_dir(&root)?;
        fs::create_dir(root.join("sparse"))?;
        let root = open_root(&root)?;
        progress(flight::Stage::Import, 0, dataset.bytes);
        // The source file handles remain read-locked until the final receipt.
        // The aliases are NTFS hard links in a sibling directory, never copies.
        let view = d.checked(ReadOnlyView::create(
            &source,
            &root,
            dataset.count,
            dataset.bytes,
            &dataset.manifest_sha256,
            || d.check().is_err(),
            |n| progress(flight::Stage::Import, n, dataset.bytes),
        ))?;
        d.check()?;
        let sandbox = Container::new_with_input(&root, &binary, view.images(), view.files())?;
        let input = worker::DirectInput {
            images: view.images(),
            scratch_cap: profile.scratch_extra,
            view: &view,
            sandbox: &sandbox,
        };
        progress(flight::Stage::Sparse, 0, 3);
        d.checked(worker::sparse_candidate_profile_inner(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            request.max_processes,
            Some(profile),
            Some(&input),
            || d.check().is_err(),
            |n, total| progress(flight::Stage::Sparse, n, total),
        ))?;
        let index = flight::model_index(&root).map_err(|_| Error::Invalid)?;
        let sparse_sha256 = d.checked(worker::sparse_model_fingerprint(
            &root,
            index,
            request.limits.max_file_bytes,
            || d.check().is_err(),
        ))?;
        progress(flight::Stage::Undistort, 0, 0);
        let candidate = d.checked(worker::prepare_ortho_candidate_inner(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            index,
            &sparse_sha256,
            request.max_processes,
            Some(profile),
            Some(&input),
            cancel,
        ))?;
        view.check()?;
        // The worker never receives write permissions on the linked source files.
        // Remove its temporary grants before publishing anything.
        drop(sandbox);
        d.check()?;
        if fs::symlink_metadata(root.join("images")).is_ok() {
            return Err(Error::Invalid);
        }
        let receipt = SparseReceipt {
            job_id: request.scope.id,
            input_sha256: dataset.manifest_sha256.clone(),
            model_sha256: candidate.model_sha256,
            registered: candidate.registered,
            total: dataset.count as usize,
        };
        validate_receipt(&receipt, &request.scope)?;
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join("input-manifest.json"))?;
        f.write_all(view.manifest())?;
        f.sync_all()?;
        drop(f);
        let marker = DirectReceipt {
            version: 1,
            input_sha256: dataset.manifest_sha256.clone(),
            count: dataset.count,
            bytes: dataset.bytes,
        };
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join("direct-input.json"))?;
        f.write_all(&serde_json::to_vec(&marker).map_err(|_| Error::Invalid)?)?;
        f.sync_all()?;
        drop(f);
        d.check()?;
        publish(&root, &receipt, &d)?;
        progress(
            flight::Stage::AwaitAlignment,
            receipt.registered as u64,
            receipt.total as u64,
        );
        Ok(receipt)
    }

    pub(super) fn prepare(
        request: PrepareRequest<'_>,
        profile: Option<&colmap::QualityProfile>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(flight::Stage, u64, u64),
    ) -> Result<SparseReceipt, Error> {
        if let Some(profile) = profile {
            return prepare_direct(request, profile, cancel, progress);
        }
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
        // Use the selected reference catalogue (metadata only) then verify the
        // exact content manifest during the single streaming copy to scratch.
        // A second full read of the originals before copying proves nothing extra.
        let paths = if let Some(paths) = ingest::reference_paths(
            &source,
            dataset.count,
            dataset.bytes,
            &dataset.manifest_sha256,
        )
        .map_err(|_| Error::SourceChanged)?
        {
            paths
        } else {
            (1..=dataset.count)
                .map(|i| source.join("images").join(format!("image_{i:06}.jpg")))
                .collect()
        };
        progress(flight::Stage::Import, 0, dataset.bytes);
        let staged = ingest::stage_jpeg_with_digest(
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
        let (_, digest) = d.checked(staged)?;
        if digest != dataset.manifest_sha256 {
            return Err(Error::SourceChanged);
        }
        let root = open_root(&root)?;
        progress(flight::Stage::Sparse, 0, 3);
        d.checked(worker::sparse_candidate_profile(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            request.max_processes,
            profile,
            || d.check().is_err(),
            |n, total| progress(flight::Stage::Sparse, n, total),
        ))?;
        let index = flight::model_index(&root).map_err(|_| Error::Invalid)?;
        let sparse_sha256 = d.checked(worker::sparse_model_fingerprint(
            &root,
            index,
            request.limits.max_file_bytes,
            || d.check().is_err(),
        ))?;
        progress(flight::Stage::Undistort, 0, 0);
        let candidate = d.checked(worker::prepare_ortho_candidate_profile(
            &root,
            request.pack,
            request.config,
            d.remaining()?,
            &dataset.manifest_sha256,
            index,
            &sparse_sha256,
            request.max_processes,
            profile,
            cancel,
        ))?;
        let proof = PreparedProof {
            model_index: index,
            sparse_sha256,
            model_sha256: candidate.model_sha256,
            registered: candidate.registered,
        };
        // The locally executed worker has already verified the copied input
        // before and after undistortion, the sparse fingerprint and reopened
        // the derived model. External import/admit still uses its full checks.
        let receipt = if profile.is_some() {
            verify_source_input(&source, dataset, &d)?;
            let receipt = SparseReceipt {
                job_id: request.scope.id,
                input_sha256: dataset.manifest_sha256.clone(),
                model_sha256: proof.model_sha256.clone(),
                registered: proof.registered,
                total: dataset.count as usize,
            };
            validate_receipt(&receipt, &request.scope)?;
            publish(&root, &receipt, &d)?;
            receipt
        } else {
            admit_with_deadline(&request.scope, &proof, &d)?
        };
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
        let receipt = read_receipt(&root)?;
        validate_receipt(&receipt, scope)?;
        verify_source_input(&source, scope.dataset, d)?;
        let marker = root.join("direct-input.json");
        match fs::symlink_metadata(&marker) {
            Ok(m) => {
                if !m.is_file() || m.len() > 4096 || root.join("images").exists() {
                    return Err(Error::Invalid);
                }
                worker::plain_path(&root, &marker, false)?;
                let mut bytes = Vec::new();
                File::open(&marker)?.take(4097).read_to_end(&mut bytes)?;
                if bytes.len() > 4096 {
                    return Err(Error::Limit);
                }
                let q: DirectReceipt =
                    serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
                let (_, hash, total) =
                    ingest::read_manifest(&root, scope.dataset.count, scope.dataset.bytes)
                        .map_err(|_| Error::Invalid)?;
                if q.version != 1
                    || q.count != scope.dataset.count
                    || q.bytes != scope.dataset.bytes
                    || q.input_sha256 != scope.dataset.manifest_sha256
                    || hash != q.input_sha256
                    || total != q.bytes
                {
                    return Err(Error::Invalid);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                verify_input(&root, scope.dataset, d)?
            }
            Err(e) => return Err(e.into()),
        }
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
            // Import a prepared package into a DIFFERENT project's exact
            // staged input. No provider executes; original files stay unchanged.
            let imported_input = temp.0.join("imported-input");
            ingest::stage_jpeg(&imported_input, &inputs, policy).unwrap();
            let imported_runs = temp.0.join("imported-runs");
            fs::create_dir(&imported_runs).unwrap();
            let imported_id = Uuid::new_v4();
            let imported = JobScope {
                input: &imported_input,
                runs: &imported_runs,
                id: imported_id,
                dataset: &dataset,
            };
            fs::write(root.join("dense/run-untrusted.sh"), b"not copied").unwrap();
            let mut updates = Vec::new();
            let receipt = import_prepared(&imported, &root, limits(), 1 << 20, &cancel, |n, t| {
                updates.push((n, t))
            })
            .unwrap();
            assert_eq!(receipt.job_id, imported_id);
            assert_eq!(receipt.model_sha256, r.model_sha256);
            let dest = imported_runs.join(imported_id.to_string());
            assert!(!dest.join("dense/run-untrusted.sh").exists());
            assert!(dest.join("import-provenance.json").is_file());
            assert_eq!(updates.last().unwrap().0, updates.last().unwrap().1);
            let (loaded, model) = reopen_for_gcp(&imported, limits(), &cancel).unwrap();
            assert_eq!(loaded, receipt);
            assert_eq!(model.views.len(), 2);
            assert!(
                import_prepared(&imported, &root, limits(), 1 << 20, &cancel, |_, _| {}).is_err()
            );
            let denied = JobScope {
                id: Uuid::new_v4(),
                ..imported
            };
            assert!(import_prepared(&denied, &root, limits(), 31, &cancel, |_, _| {}).is_err());
            assert!(!imported_runs.join(denied.id.to_string()).exists());
            let mut data = fs::read(root.join("dense/images/image_000001.jpg")).unwrap();
            data[6] ^= 1;
            fs::write(root.join("dense/images/image_000001.jpg"), &data).unwrap();
            assert!(
                import_prepared(&denied, &root, limits(), 1 << 20, &cancel, |_, _| {}).is_err()
            );
            assert!(!imported_runs.join(denied.id.to_string()).exists());
            data[6] ^= 1;
            fs::write(root.join("dense/images/image_000001.jpg"), &data).unwrap();
            cancel.store(true, Ordering::Release);
            assert!(matches!(
                import_prepared(&denied, &root, limits(), 1 << 20, &cancel, |_, _| {}),
                Err(Error::Cancelled)
            ));
            cancel.store(false, Ordering::Release);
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
