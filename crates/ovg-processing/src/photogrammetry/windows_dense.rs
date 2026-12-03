//! Host-only Windows CUDA dense candidate using a private prepared-model snapshot.
//! Job Objects bound process lifetime and host memory. They do NOT enforce
//! filesystem/network isolation, CUDA device isolation, VRAM or disk quotas.
//! The trusted host must establish those gates and qualify the entire provider
//! pack independently. No Desktop IPC or production capability is registered.
#[cfg_attr(not(windows), allow(unused_imports))]
use super::{
    colmap,
    dense_job::Qualification,
    flight, fused_ply, hardware,
    local_worker::{ApprovedPack, Limits},
    windows_job::{self, JobScope},
    windows_worker::{self, Error},
    Budget, Device,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool};

#[derive(Debug)]
pub enum DenseError {
    Invalid,
    Unqualified,
    Budget,
    Unsupported,
    Worker(Error),
    Cloud(fused_ply::Error),
    Surface(super::cloud_dsm::Error),
    Io(std::io::Error),
}
impl From<Error> for DenseError {
    fn from(e: Error) -> Self {
        Self::Worker(e)
    }
}
impl From<std::io::Error> for DenseError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

#[derive(Debug, Clone)]
pub struct SnapshotProof {
    pub model_sha256: String,
    pub snapshot_sha256: String,
    pub images: usize,
    pub bytes: u64,
}
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub max_image_side: u32,
    pub source_views: u16,
    pub cache_gib: u16,
    pub threads: u16,
}
pub struct Request<'a> {
    pub scope: &'a JobScope<'a>,
    pub proof: &'a SnapshotProof,
    pub worker: &'a Path,
    pub pack: &'a ApprovedPack,
    /// Operator-provisioned qualification, never sourced from the WebView.
    pub qualification: &'a Qualification,
    pub telemetry: hardware::Snapshot,
    pub budget: Budget,
    pub limits: Limits,
    pub settings: Settings,
    pub cloud: fused_ply::Policy,
    pub max_processes: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DenseReceipt {
    pub sparse_id: uuid::Uuid,
    pub model_sha256: String,
    pub snapshot_sha256: String,
    pub provider_sha256: String,
    pub gpu_uuid: String,
    pub cloud_sha256: String,
    pub cloud_bytes: u64,
    pub points: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub normals: bool,
}

/// CPU terrain products require the same admitted dense receipt and the same
/// independent GCP alignment. A dense cloud alone is not georeferenced.
pub struct SurfaceRequest<'a> {
    pub scope: &'a JobScope<'a>,
    pub proof: &'a SnapshotProof,
    pub dense: &'a DenseReceipt,
    pub alignment: &'a flight::QualifiedAlignment,
    pub worker: &'a Path,
    pub output: &'a Path,
    pub grid: super::ortho::Grid,
    pub dsm_policy: super::cloud_dsm::Policy,
    pub dtm_policy: super::cloud_dsm::Policy,
    pub ground: super::pmf::Policy,
    pub limits: Limits,
    pub budget: Budget,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RasterReceipt {
    pub sha256: String,
    pub points: u64,
    pub inside: u64,
    pub cells: u64,
    pub covered: u64,
    pub min_z: f32,
    pub max_z: f32,
}
impl From<super::cloud_dsm::Receipt> for RasterReceipt {
    fn from(r: super::cloud_dsm::Receipt) -> Self {
        Self {
            sha256: r.sha256,
            points: r.points,
            inside: r.inside,
            cells: r.cells,
            covered: r.covered,
            min_z: r.min_z,
            max_z: r.max_z,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceReceipt {
    pub sparse_id: uuid::Uuid,
    pub model_sha256: String,
    pub snapshot_sha256: String,
    pub cloud_sha256: String,
    pub alignment_sha256: String,
    pub epsg: u16,
    pub vertical_datum: String,
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub width: u32,
    pub height: u32,
    pub dsm: RasterReceipt,
    pub dtm: RasterReceipt,
}

/// Canonical identity of a qualified local-to-metric transform.
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
pub(super) fn alignment_sha256(aligned: &flight::QualifiedAlignment) -> String {
    use sha2::{Digest, Sha256};
    let transform = aligned.transform();
    let mut h = Sha256::new();
    h.update(b"ovg-metric-alignment-v1\0");
    h.update(aligned.model_sha256().as_bytes());
    h.update(aligned.epsg().to_le_bytes());
    h.update(aligned.vertical_datum().as_bytes());
    for v in std::iter::once(transform.scale)
        .chain(transform.rotation.iter().flatten().copied())
        .chain(transform.offset.iter().copied())
    {
        h.update(v.to_le_bytes());
    }
    format!("{:x}", h.finalize())
}

#[cfg(windows)]
pub(super) fn verify_export_source(
    r: &super::windows_export::Request<'_>,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<super::local_worker::Prepared, DenseError> {
    native::verify_export_source(r, limits, cancel)
}

/// Build raw little-endian f32 DSM and candidate DTM. Both products and their
/// hashes must pass before the completion receipt is published. The host owns
/// external quota enforcement and any independent terrain accuracy checks.
pub fn build_surfaces(
    r: SurfaceRequest<'_>,
    cancel: &AtomicBool,
) -> Result<SurfaceReceipt, DenseError> {
    let n = u64::from(r.grid.width) * u64::from(r.grid.height);
    if r.dense.sparse_id != r.scope.id
        || r.dense.model_sha256 != r.proof.model_sha256
        || r.dense.snapshot_sha256 != r.proof.snapshot_sha256
        || r.alignment.model_sha256() != r.dense.model_sha256
        || !r.alignment.report.passed
        || !super::digest(&r.dense.cloud_sha256)
        || !super::digest(&r.dense.provider_sha256)
        || !windows_worker::valid_gpu_uuid(&r.dense.gpu_uuid)
        || r.dense.points == 0
        || r.dense.cloud_bytes == 0
        || r.dense.points
            > r.dsm_policy
                .cloud
                .max_points
                .min(r.dtm_policy.cloud.max_points)
        || r.dense.cloud_bytes
            > r.dsm_policy
                .cloud
                .max_bytes
                .min(r.dtm_policy.cloud.max_bytes)
        || r.dense
            .min
            .iter()
            .chain(r.dense.max.iter())
            .any(|v| !v.is_finite())
        || !r.output.is_absolute()
        || !r.worker.is_absolute()
        || r.output == r.worker
        || n == 0
        || n > 16_000_000
        || !r.grid.gsd.is_finite()
        || r.grid.gsd <= 0.
        || !r.grid.origin_x.is_finite()
        || !r.grid.origin_y.is_finite()
        || r.alignment.vertical_datum().is_empty()
    {
        return Err(DenseError::Invalid);
    }
    if !super::local_worker::valid_limits(r.limits)
        || r.proof.bytes > r.budget.scratch_bytes
        || r.budget.host_bytes == 0
        || r.dsm_policy.max_work_bytes > r.budget.host_bytes / 2
        || r.dtm_policy.max_work_bytes > r.budget.host_bytes / 2
        || r.ground.max_work_bytes > r.dtm_policy.max_work_bytes
        || n.checked_mul(8).is_none_or(|v| v > r.budget.scratch_bytes)
        || n.checked_mul(4).is_none_or(|v| v > r.limits.max_file_bytes)
    {
        return Err(DenseError::Budget);
    }
    #[cfg(windows)]
    {
        native::surfaces(r, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (r, cancel);
        Err(DenseError::Unsupported)
    }
}

/// Check declared qualification and measured capacity BEFORE any staging.
/// A CUDA visibility environment variable is not an independent qualification.
pub fn admit_gpu(r: &Request<'_>) -> Result<(), DenseError> {
    let q = r.qualification;
    if q.device != Device::Cuda
        || !q.offline
        || !q.aggregate_limits
        || !windows_worker::valid_gpu_uuid(&q.physical_gpu)
        || q.driver.trim().is_empty()
        || q.driver.len() > 256
        || !super::digest(&q.build_sha256)
        || r.pack.sha256 != q.build_sha256
        || !r.pack.binary.is_absolute()
        || !super::digest(&r.proof.model_sha256)
        || !super::digest(&r.proof.snapshot_sha256)
        || !(2..=4096).contains(&r.proof.images)
        || r.proof.bytes == 0
    {
        return Err(DenseError::Unqualified);
    }
    let gpu = r
        .telemetry
        .gpu
        .filter(|g| g.device == Device::Cuda && g.qualified && !g.unified_memory)
        .ok_or(DenseError::Unqualified)?;
    let b = r.budget;
    let reserve = 1u64 << 30;
    let disk = (5u64 << 30).max(r.telemetry.volume_bytes / 10);
    if !b.fits(q.max_budget)
        || b.device_bytes < reserve
        || gpu.total_bytes == 0
        || gpu.available_bytes > gpu.total_bytes
        || b.device_bytes > gpu.available_bytes.saturating_sub(reserve / 2)
        || b.device_bytes > gpu.total_bytes / 4 * 3
        || r.telemetry.available_bytes > r.telemetry.physical_bytes
        || r.telemetry.free_bytes > r.telemetry.volume_bytes
        || b.host_bytes > r.telemetry.available_bytes.saturating_sub(reserve)
        || b.scratch_bytes > r.telemetry.free_bytes.saturating_sub(disk)
        || b.threads > r.telemetry.logical_cpus
        || !(1..=32).contains(&r.max_processes)
        || !super::local_worker::valid_limits(r.limits)
        || r.limits.address_space_bytes > b.host_bytes
        || r.proof.bytes > b.scratch_bytes
        || r.cloud.max_bytes > r.limits.max_file_bytes
        || r.proof
            .bytes
            .checked_add(r.cloud.max_bytes)
            .is_none_or(|n| n > b.scratch_bytes)
        || r.cloud.max_bytes < 64
        || r.cloud.max_points == 0
        || r.cloud.max_points > 1_000_000_000
        || !r.cloud.max_abs_coordinate.is_finite()
        || r.cloud.max_abs_coordinate <= 0.
        || r.settings.threads > b.threads
        || u64::from(r.settings.cache_gib) * reserve > r.limits.address_space_bytes / 2
    {
        return Err(DenseError::Budget);
    }
    plan_prepared(r.worker, r.proof.images, r.settings)?;
    Ok(())
}

/// No second undistortion. Dense and GCP must use the exact same camera frame.
pub fn plan_prepared(
    root: &Path,
    images: usize,
    s: Settings,
) -> Result<Vec<colmap::Step>, DenseError> {
    if !(2..=4096).contains(&images)
        || !(1..=32).contains(&s.threads)
        || !(128..=8192).contains(&s.max_image_side)
    {
        return Err(DenseError::Invalid);
    }
    let layout =
        colmap::Layout::from_host_root(root.to_owned()).map_err(|_| DenseError::Invalid)?;
    let config = colmap::Config {
        image_count: images as u32,
        max_image_side: s.max_image_side,
        threads: s.threads,
        device: Device::Cuda,
        gpu_index: Some(0),
        pairing: if images <= 250 {
            colmap::Pairing::ExhaustiveSmall
        } else {
            colmap::Pairing::Sequential { overlap: 20 }
        },
    };
    let plan = colmap::dense_plan(&layout, &config, Some(0), s.source_views, s.cache_gib)
        .map_err(|_| DenseError::Invalid)?;
    Ok(plan.into_iter().skip(1).collect())
}

pub fn inspect_snapshot(
    scope: &JobScope<'_>,
    limits: Limits,
    max_bytes: u64,
    cancel: &AtomicBool,
) -> Result<SnapshotProof, DenseError> {
    #[cfg(windows)]
    {
        native::inspect(scope, limits, max_bytes, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (scope, limits, max_bytes, cancel);
        Err(DenseError::Unsupported)
    }
}

/// Host-only staging, independently testable on machines without a CUDA GPU.
/// No processes run and no dense result or completion marker is created.
pub fn stage_snapshot(
    scope: &JobScope<'_>,
    proof: &SnapshotProof,
    worker: &Path,
    limits: Limits,
    max_bytes: u64,
    cancel: &AtomicBool,
) -> Result<(), DenseError> {
    #[cfg(windows)]
    {
        native::stage(scope, proof, worker, limits, max_bytes, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (scope, proof, worker, limits, max_bytes, cancel);
        Err(DenseError::Unsupported)
    }
}

/// Actual fixed native COLMAP depth/fusion route. Deliberately not wired to UI.
/// Caller must prove the host gates; a qualifying struct does not create a sandbox.
pub fn run(
    r: Request<'_>,
    cancel: &AtomicBool,
    progress: impl FnMut(colmap::Stage),
) -> Result<DenseReceipt, DenseError> {
    admit_gpu(&r)?;
    #[cfg(windows)]
    {
        native::run(r, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (r, cancel, progress);
        Err(DenseError::Unsupported)
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeSet,
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::PathBuf,
        sync::atomic::Ordering,
        time::Instant,
    };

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
        fn remaining(&self) -> Result<Limits, DenseError> {
            if self.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled.into());
            }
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
        fn check(&self) -> Result<(), DenseError> {
            self.remaining().map(|_| ())
        }
    }
    struct Entry {
        rel: PathBuf,
        bytes: u64,
        sha256: String,
    }
    struct Inventory {
        root: PathBuf,
        proof: SnapshotProof,
        names: Vec<String>,
        entries: Vec<Entry>,
    }

    fn root_dir(path: &Path) -> Result<PathBuf, DenseError> {
        let root = path.canonicalize()?;
        windows_worker::plain_path(&root, path, true)?;
        Ok(root)
    }
    fn source_root(scope: &JobScope<'_>) -> Result<PathBuf, DenseError> {
        let runs = root_dir(scope.runs)?;
        root_dir(&runs.join(scope.id.to_string()))
    }
    fn hash_file(
        root: &Path,
        path: &Path,
        remaining: u64,
        d: &Deadline<'_>,
    ) -> Result<(u64, String), DenseError> {
        d.check()?;
        let meta = windows_worker::plain_path(root, path, false)?;
        if meta.len() == 0 || meta.len() > remaining || meta.len() > d.limits.max_file_bytes {
            return Err(DenseError::Budget);
        }
        let mut file = File::open(path)?;
        let mut sha = Sha256::new();
        let mut n = 0u64;
        let mut buffer = [0; 65536];
        loop {
            d.check()?;
            let k = file.read(&mut buffer)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(DenseError::Budget)?;
            if n > meta.len() {
                return Err(DenseError::Invalid);
            }
            sha.update(&buffer[..k]);
        }
        if n != meta.len() {
            return Err(DenseError::Invalid);
        }
        Ok((n, format!("{:x}", sha.finalize())))
    }
    fn inventory(
        root: PathBuf,
        model_sha: String,
        names: Vec<String>,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<Inventory, DenseError> {
        d.check()?;
        if cap == 0 || !(2..=4096).contains(&names.len()) {
            return Err(DenseError::Invalid);
        }
        for rel in ["dense", "dense/images", "dense/sparse"] {
            windows_worker::plain_path(&root, &root.join(rel), true)?;
        }
        let mut names = names;
        names.sort();
        // Generated staged image names only, not arbitrary caller file paths.
        let expected: BTreeSet<_> = names.iter().cloned().collect();
        if expected.len() != names.len()
            || names.iter().any(|n| {
                !n.strip_prefix("image_")
                    .and_then(|s| s.strip_suffix(".jpg"))
                    .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
            })
        {
            return Err(DenseError::Invalid);
        }
        let mut actual = BTreeSet::new();
        for entry in fs::read_dir(root.join("dense/images"))? {
            d.check()?;
            let e = entry?;
            let name = e
                .file_name()
                .into_string()
                .map_err(|_| DenseError::Invalid)?;
            if !expected.contains(&name) || !actual.insert(name) {
                return Err(DenseError::Invalid);
            }
        }
        if actual != expected {
            return Err(DenseError::Invalid);
        }
        let mut model_names = BTreeSet::new();
        for entry in fs::read_dir(root.join("dense/sparse"))? {
            d.check()?;
            let name = entry?
                .file_name()
                .into_string()
                .map_err(|_| DenseError::Invalid)?;
            if !matches!(
                name.as_str(),
                "cameras.bin" | "images.bin" | "points3D.bin" | "rigs.bin" | "frames.bin"
            ) || !model_names.insert(name)
            {
                return Err(DenseError::Invalid);
            }
        }
        if ["cameras.bin", "images.bin", "points3D.bin"]
            .iter()
            .any(|n| !model_names.contains(*n))
            || model_names.contains("rigs.bin") != model_names.contains("frames.bin")
        {
            return Err(DenseError::Invalid);
        }
        let mut rels: Vec<_> = names
            .iter()
            .map(|n| format!("dense/images/{n}"))
            .chain(model_names.iter().map(|n| format!("dense/sparse/{n}")))
            .collect();
        rels.sort();
        let mut bytes = 0u64;
        let mut digest = Sha256::new();
        digest.update(b"ovg-windows-prepared-dense-snapshot-v1\0");
        digest.update(model_sha.as_bytes());
        let mut entries = Vec::new();
        for rel in rels {
            let path = PathBuf::from(&rel);
            let (n, sha) = hash_file(
                &root,
                &root.join(&path),
                cap.checked_sub(bytes).ok_or(DenseError::Budget)?,
                d,
            )?;
            bytes = bytes.checked_add(n).ok_or(DenseError::Budget)?;
            digest.update((rel.len() as u32).to_le_bytes());
            digest.update(rel.as_bytes());
            digest.update(n.to_le_bytes());
            digest.update(sha.as_bytes());
            entries.push(Entry {
                rel: path,
                bytes: n,
                sha256: sha,
            });
        }
        Ok(Inventory {
            root,
            names,
            proof: SnapshotProof {
                model_sha256: model_sha,
                snapshot_sha256: format!("{:x}", digest.finalize()),
                images: expected.len(),
                bytes,
            },
            entries,
        })
    }
    fn read_source(
        scope: &JobScope<'_>,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<Inventory, DenseError> {
        let (receipt, model) = windows_job::reopen_for_gcp(scope, d.remaining()?, d.cancel)?;
        let root = source_root(scope)?;
        let names = model.views.into_iter().map(|v| v.name).collect();
        inventory(root, receipt.model_sha256, names, cap, d)
    }
    fn same(a: &SnapshotProof, b: &SnapshotProof) -> bool {
        a.model_sha256 == b.model_sha256
            && a.snapshot_sha256 == b.snapshot_sha256
            && a.images == b.images
            && a.bytes == b.bytes
    }
    fn copy_one(
        source: &Inventory,
        dst: &Path,
        e: &Entry,
        d: &Deadline<'_>,
    ) -> Result<(), DenseError> {
        d.check()?;
        let path = source.root.join(&e.rel);
        let m = windows_worker::plain_path(&source.root, &path, false)?;
        if m.len() != e.bytes {
            return Err(DenseError::Invalid);
        }
        let mut src = File::open(path)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst.join(&e.rel))?;
        let mut hash = Sha256::new();
        let mut count = 0u64;
        let mut b = [0; 65536];
        loop {
            d.check()?;
            let n = src.read(&mut b)?;
            if n == 0 {
                break;
            }
            count = count.checked_add(n as u64).ok_or(DenseError::Budget)?;
            if count > e.bytes {
                return Err(DenseError::Invalid);
            }
            hash.update(&b[..n]);
            out.write_all(&b[..n])?;
        }
        if count != e.bytes || format!("{:x}", hash.finalize()) != e.sha256 {
            return Err(DenseError::Invalid);
        }
        out.sync_all()?;
        Ok(())
    }
    fn stage_inner(
        scope: &JobScope<'_>,
        proof: &SnapshotProof,
        worker: &Path,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<Inventory, DenseError> {
        if !worker.is_absolute() {
            return Err(DenseError::Invalid);
        }
        let source = read_source(scope, cap, d)?;
        if !same(&source.proof, proof) {
            return Err(DenseError::Invalid);
        }
        let parent = root_dir(worker.parent().ok_or(DenseError::Invalid)?)?;
        let leaf = worker.file_name().ok_or(DenseError::Invalid)?;
        let dest = parent.join(leaf);
        let input = root_dir(scope.input)?;
        if dest.starts_with(&source.root)
            || dest.starts_with(&input)
            || source.root.starts_with(&dest)
            || input.starts_with(&dest)
        {
            return Err(DenseError::Invalid);
        }
        // create_dir is a no-overwrite gate. Keep partial candidate for host reconciliation.
        fs::create_dir(&dest)?;
        for rel in ["dense", "dense/images", "dense/sparse"] {
            fs::create_dir(dest.join(rel))?;
        }
        for e in &source.entries {
            copy_one(&source, &dest, e, d)?;
        }
        let staged = inventory(
            root_dir(&dest)?,
            proof.model_sha256.clone(),
            source.names.clone(),
            cap,
            d,
        )?;
        if !same(&staged.proof, proof) {
            return Err(DenseError::Invalid);
        }
        let refreshed = read_source(scope, cap, d)?;
        if !same(&refreshed.proof, proof) {
            return Err(DenseError::Invalid);
        }
        Ok(staged)
    }
    pub(super) fn inspect(
        scope: &JobScope<'_>,
        limits: Limits,
        cap: u64,
        cancel: &AtomicBool,
    ) -> Result<SnapshotProof, DenseError> {
        Ok(read_source(scope, cap, &Deadline::new(limits, cancel))?.proof)
    }
    pub(super) fn stage(
        scope: &JobScope<'_>,
        proof: &SnapshotProof,
        worker: &Path,
        limits: Limits,
        cap: u64,
        cancel: &AtomicBool,
    ) -> Result<(), DenseError> {
        stage_inner(scope, proof, worker, cap, &Deadline::new(limits, cancel)).map(|_| ())
    }
    fn write_new(path: &Path, bytes: &[u8]) -> Result<(), DenseError> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    }
    fn publish(root: &Path, receipt: &DenseReceipt, d: &Deadline<'_>) -> Result<(), DenseError> {
        let b = serde_json::to_vec(receipt).map_err(|_| DenseError::Invalid)?;
        if b.len() > 4096 {
            return Err(DenseError::Invalid);
        }
        let tmp = root.join(format!(".dense-receipt-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            write_new(&tmp, &b)?;
            d.check()?;
            fs::hard_link(&tmp, root.join("dense-receipt.json"))?;
            Ok(())
        })();
        let _ = fs::remove_file(tmp);
        result
    }
    fn verify_cloud(
        root: &Path,
        policy: fused_ply::Policy,
        d: &Deadline<'_>,
    ) -> Result<(u64, String, fused_ply::Summary), DenseError> {
        let path = root.join("dense/fused.ply");
        windows_worker::plain_path(root, &root.join("dense"), true)?;
        let (bytes, sha) = hash_file(root, &path, policy.max_bytes, d)?;
        let summary = fused_ply::verify(File::open(&path)?, policy, || d.check().is_err())
            .map_err(DenseError::Cloud)?;
        let (after_bytes, after_sha) = hash_file(root, &path, policy.max_bytes, d)?;
        if bytes != after_bytes || sha != after_sha {
            return Err(DenseError::Invalid);
        }
        Ok((bytes, sha, summary))
    }
    fn read_dense_receipt(root: &Path) -> Result<DenseReceipt, DenseError> {
        let path = root.join("dense-receipt.json");
        let meta = windows_worker::plain_path(root, &path, false)?;
        if meta.len() == 0 || meta.len() > 4096 {
            return Err(DenseError::Invalid);
        }
        let mut b = Vec::with_capacity(meta.len() as usize);
        File::open(path)?.take(4097).read_to_end(&mut b)?;
        if b.len() as u64 != meta.len() {
            return Err(DenseError::Invalid);
        }
        serde_json::from_slice(&b).map_err(|_| DenseError::Invalid)
    }
    fn check_dense(
        worker: &Path,
        expected: &DenseReceipt,
        proof: &SnapshotProof,
        names: &[String],
        cap: u64,
        policy: fused_ply::Policy,
        d: &Deadline<'_>,
    ) -> Result<(), DenseError> {
        if read_dense_receipt(worker)? != *expected {
            return Err(DenseError::Invalid);
        }
        let snapshot = inventory(
            worker.to_owned(),
            proof.model_sha256.clone(),
            names.to_vec(),
            cap,
            d,
        )?;
        if !same(&snapshot.proof, proof) {
            return Err(DenseError::Invalid);
        }
        let (bytes, sha, summary) = verify_cloud(worker, policy, d)?;
        if bytes != expected.cloud_bytes
            || sha != expected.cloud_sha256
            || summary.count != expected.points
            || summary.min != expected.min
            || summary.max != expected.max
            || summary.normals != expected.normals
        {
            return Err(DenseError::Invalid);
        }
        Ok(())
    }
    fn build_pair(
        cloud: &Path,
        output: &Path,
        grid: super::super::ortho::Grid,
        alignment: super::super::colmap_model::Alignment,
        dsm_policy: super::super::cloud_dsm::Policy,
        dtm_policy: super::super::cloud_dsm::Policy,
        ground: super::super::pmf::Policy,
        d: &Deadline<'_>,
    ) -> Result<(RasterReceipt, RasterReceipt), DenseError> {
        use super::super::cloud_dsm;
        let dsm = cloud_dsm::build(
            File::open(cloud)?,
            &output.join("dsm.raw"),
            grid,
            alignment,
            dsm_policy,
            || d.check().is_err(),
        )
        .map_err(DenseError::Surface)?;
        d.check()?;
        let dtm = cloud_dsm::build_pmf_dtm(
            File::open(cloud)?,
            &output.join("dtm.raw"),
            grid,
            alignment,
            dtm_policy,
            ground,
            || d.check().is_err(),
        )
        .map_err(DenseError::Surface)?;
        d.check()?;
        for (name, expected) in [("dsm.raw", &dsm), ("dtm.raw", &dtm)] {
            let (bytes, sha) = hash_file(output, &output.join(name), d.limits.max_file_bytes, d)?;
            if bytes != u64::from(grid.width) * u64::from(grid.height) * 4 || sha != expected.sha256
            {
                return Err(DenseError::Invalid);
            }
        }
        Ok((dsm.into(), dtm.into()))
    }
    pub(super) fn surfaces(
        r: SurfaceRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<SurfaceReceipt, DenseError> {
        let d = Deadline::new(r.limits, cancel);
        let source = read_source(r.scope, r.budget.scratch_bytes, &d)?;
        if !same(&source.proof, r.proof) {
            return Err(DenseError::Invalid);
        }
        let worker = root_dir(r.worker)?;
        let parent = root_dir(r.output.parent().ok_or(DenseError::Invalid)?)?;
        let output = parent.join(r.output.file_name().ok_or(DenseError::Invalid)?);
        let input = root_dir(r.scope.input)?;
        if output.starts_with(&worker)
            || output.starts_with(&source.root)
            || output.starts_with(&input)
            || worker.starts_with(&output)
            || source.root.starts_with(&output)
            || input.starts_with(&output)
        {
            return Err(DenseError::Invalid);
        }
        check_dense(
            &worker,
            r.dense,
            r.proof,
            &source.names,
            r.budget.scratch_bytes,
            r.dsm_policy.cloud,
            &d,
        )?;
        fs::create_dir(&output)?;
        let output = root_dir(&output)?;
        let transform = r.alignment.transform();
        let (dsm, dtm) = build_pair(
            &worker.join("dense/fused.ply"),
            &output,
            r.grid,
            transform,
            r.dsm_policy,
            r.dtm_policy,
            r.ground,
            &d,
        )?;
        // Revalidate both source and copied model/PLY before marking completion.
        let refreshed = read_source(r.scope, r.budget.scratch_bytes, &d)?;
        if !same(&refreshed.proof, r.proof) {
            return Err(DenseError::Invalid);
        }
        check_dense(
            &worker,
            r.dense,
            r.proof,
            &refreshed.names,
            r.budget.scratch_bytes,
            r.dtm_policy.cloud,
            &d,
        )?;
        let receipt = SurfaceReceipt {
            sparse_id: r.scope.id,
            model_sha256: r.proof.model_sha256.clone(),
            snapshot_sha256: r.proof.snapshot_sha256.clone(),
            cloud_sha256: r.dense.cloud_sha256.clone(),
            alignment_sha256: super::alignment_sha256(r.alignment),
            epsg: r.alignment.epsg(),
            vertical_datum: r.alignment.vertical_datum().to_owned(),
            origin_x: r.grid.origin_x,
            origin_y: r.grid.origin_y,
            gsd: r.grid.gsd,
            width: r.grid.width,
            height: r.grid.height,
            dsm,
            dtm,
        };
        let b = serde_json::to_vec(&receipt).map_err(|_| DenseError::Invalid)?;
        if b.len() > 4096 {
            return Err(DenseError::Invalid);
        }
        let tmp = output.join(format!(".surface-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            write_new(&tmp, &b)?;
            d.check()?;
            fs::hard_link(&tmp, output.join("surface-receipt.json"))?;
            Ok::<(), DenseError>(())
        })();
        let _ = fs::remove_file(tmp);
        result?;
        Ok(receipt)
    }

    pub(super) fn verify_export_source(
        r: &super::super::windows_export::Request<'_>,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> Result<super::super::local_worker::Prepared, DenseError> {
        let d = Deadline::new(limits, cancel);
        let s = r.surface;
        let source = read_source(r.scope, r.budget.scratch_bytes, &d)?;
        if !same(&source.proof, r.proof)
            || s.sparse_id != r.scope.id
            || r.dense.sparse_id != r.scope.id
            || s.model_sha256 != r.proof.model_sha256
            || r.dense.model_sha256 != r.proof.model_sha256
            || s.snapshot_sha256 != r.proof.snapshot_sha256
            || r.dense.snapshot_sha256 != r.proof.snapshot_sha256
            || s.cloud_sha256 != r.dense.cloud_sha256
            || s.model_sha256 != r.alignment.model_sha256()
            || s.alignment_sha256 != super::alignment_sha256(r.alignment)
            || s.epsg != r.alignment.epsg()
            || s.vertical_datum != r.alignment.vertical_datum()
            || !r.alignment.report.passed
        {
            return Err(DenseError::Invalid);
        }
        let worker = root_dir(r.worker)?;
        check_dense(
            &worker,
            r.dense,
            r.proof,
            &source.names,
            r.budget.scratch_bytes,
            r.cloud_policy,
            &d,
        )?;
        let surface = root_dir(r.surface_dir)?;
        let path = surface.join("surface-receipt.json");
        let meta = windows_worker::plain_path(&surface, &path, false)?;
        if meta.len() == 0 || meta.len() > 4096 {
            return Err(DenseError::Invalid);
        }
        let mut bytes = Vec::new();
        File::open(path)?.take(4097).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len() {
            return Err(DenseError::Invalid);
        }
        let receipt: SurfaceReceipt =
            serde_json::from_slice(&bytes).map_err(|_| DenseError::Invalid)?;
        if receipt != *s {
            return Err(DenseError::Invalid);
        }
        let n = u64::from(s.width) * u64::from(s.height);
        if n == 0 || n > 16_000_000 {
            return Err(DenseError::Invalid);
        }
        for (file, q) in [("dsm.raw", &s.dsm), ("dtm.raw", &s.dtm)] {
            if q.cells != n
                || q.points != r.dense.points
                || q.inside > q.points
                || q.covered == 0
                || q.covered > n
                || !q.min_z.is_finite()
                || !q.max_z.is_finite()
                || q.min_z > q.max_z
            {
                return Err(DenseError::Invalid);
            }
            let (bytes, sha) = hash_file(&surface, &surface.join(file), n * 4, &d)?;
            if bytes != n * 4 || sha != q.sha256 {
                return Err(DenseError::Invalid);
            }
        }
        let (saved, model) = windows_job::reopen_for_gcp(r.scope, d.remaining()?, cancel)?;
        if saved.model_sha256 != s.model_sha256 {
            return Err(DenseError::Invalid);
        }
        Ok(model)
    }

    pub(super) fn run(
        r: Request<'_>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(colmap::Stage),
    ) -> Result<DenseReceipt, DenseError> {
        let d = Deadline::new(r.limits, cancel);
        let binary = super::super::local_worker::verify(r.pack).map_err(Error::Pack)?;
        let parent = root_dir(r.worker.parent().ok_or(DenseError::Invalid)?)?;
        if binary.starts_with(parent.join(r.worker.file_name().ok_or(DenseError::Invalid)?))
            || binary.starts_with(source_root(r.scope)?)
            || binary.starts_with(root_dir(r.scope.input)?)
        {
            return Err(DenseError::Invalid);
        }
        let staged = stage_inner(r.scope, r.proof, r.worker, r.budget.scratch_bytes, &d)?;
        let stereo = staged.root.join("dense/stereo");
        fs::create_dir(&stereo)?;
        for name in ["depth_maps", "normal_maps", "consistency_graphs"] {
            fs::create_dir(stereo.join(name))?;
        }
        let cfg = colmap::patch_match_config(&staged.names, r.settings.source_views)
            .map_err(|_| DenseError::Invalid)?;
        write_new(&stereo.join("patch-match.cfg"), cfg.as_bytes())?;
        write_new(
            &stereo.join("fusion.cfg"),
            format!("{}\n", staged.names.join("\n")).as_bytes(),
        )?;
        for step in plan_prepared(&staged.root, staged.names.len(), r.settings)? {
            d.check()?;
            // Recheck the pinned executable before each process launch.
            if super::super::local_worker::verify(r.pack).map_err(Error::Pack)? != binary {
                return Err(DenseError::Invalid);
            }
            progress(step.stage);
            windows_worker::run_cuda_step(
                &staged.root,
                &binary,
                &step,
                r.limits.address_space_bytes,
                r.max_processes,
                d.remaining()?.timeout,
                &r.qualification.physical_gpu,
                &mut || d.check().is_err(),
            )?;
        }
        let refreshed = inventory(
            staged.root.clone(),
            r.proof.model_sha256.clone(),
            staged.names,
            r.budget.scratch_bytes,
            &d,
        )?;
        if !same(&refreshed.proof, r.proof) {
            return Err(DenseError::Invalid);
        }
        let source = read_source(r.scope, r.budget.scratch_bytes, &d)?;
        if !same(&source.proof, r.proof) {
            return Err(DenseError::Invalid);
        }
        let (cloud_bytes, cloud_sha256, summary) = verify_cloud(&staged.root, r.cloud, &d)?;
        let receipt = DenseReceipt {
            sparse_id: r.scope.id,
            model_sha256: r.proof.model_sha256.clone(),
            snapshot_sha256: r.proof.snapshot_sha256.clone(),
            provider_sha256: r.pack.sha256.clone(),
            gpu_uuid: r.qualification.physical_gpu.clone(),
            cloud_sha256,
            cloud_bytes,
            points: summary.count,
            min: summary.min,
            max: summary.max,
            normals: summary.normals,
        };
        publish(&staged.root, &receipt, &d)?;
        Ok(receipt)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn snapshot_binds_rigs_and_frames_and_refuses_extra_files() {
            let root = std::env::temp_dir().join(format!("ovg-dense-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(root.join("dense/images")).unwrap();
            fs::create_dir_all(root.join("dense/sparse")).unwrap();
            let root = root.canonicalize().unwrap();
            let names = vec!["image_000001.jpg".into(), "image_000002.jpg".into()];
            for n in &names {
                fs::write(root.join("dense/images").join(n), b"fixture").unwrap();
            }
            for n in [
                "cameras.bin",
                "images.bin",
                "points3D.bin",
                "rigs.bin",
                "frames.bin",
            ] {
                fs::write(root.join("dense/sparse").join(n), n.as_bytes()).unwrap();
            }
            let cancel = AtomicBool::new(false);
            let d = Deadline::new(
                Limits {
                    timeout: std::time::Duration::from_secs(5),
                    address_space_bytes: 1 << 30,
                    max_file_bytes: 1 << 20,
                    input_bytes: 1 << 20,
                },
                &cancel,
            );
            let hash = inventory(root.clone(), "a".repeat(64), names.clone(), 1 << 20, &d)
                .unwrap()
                .proof;
            fs::write(root.join("dense/sparse/frames.bin"), b"changed").unwrap();
            let next = inventory(root.clone(), "a".repeat(64), names.clone(), 1 << 20, &d)
                .unwrap()
                .proof;
            assert!(!same(&hash, &next));
            fs::write(root.join("dense/images/unexpected.jpg"), b"extra").unwrap();
            assert!(inventory(root.clone(), "a".repeat(64), names, 1 << 20, &d).is_err());
            let _ = fs::remove_dir_all(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prepared_plan_skips_undistortion_and_uses_only_gpu_zero() {
        let root = std::env::temp_dir().join("dense-job");
        let plan = plan_prepared(
            &root,
            20,
            Settings {
                max_image_side: 1200,
                source_views: 5,
                cache_gib: 1,
                threads: 2,
            },
        )
        .unwrap();
        assert_eq!(
            plan.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![colmap::Stage::Depth, colmap::Stage::Fuse]
        );
        assert!(plan[0]
            .args
            .windows(2)
            .any(|w| w[0] == "--PatchMatchStereo.gpu_index" && w[1] == "0"));
        assert!(plan_prepared(
            &root,
            1,
            Settings {
                max_image_side: 1200,
                source_views: 5,
                cache_gib: 1,
                threads: 2
            }
        )
        .is_err());
    }
    #[test]
    fn absent_gpu_or_unqualified_host_cannot_stage_or_launch() {
        let input = std::env::temp_dir().join("input");
        let runs = std::env::temp_dir().join("runs");
        let dataset = windows_job::DatasetIdentity {
            manifest_sha256: "a".repeat(64),
            count: 20,
            bytes: 100,
        };
        let scope = JobScope {
            input: &input,
            runs: &runs,
            id: uuid::Uuid::new_v4(),
            dataset: &dataset,
        };
        let proof = SnapshotProof {
            model_sha256: "a".repeat(64),
            snapshot_sha256: "b".repeat(64),
            images: 20,
            bytes: 100,
        };
        let worker = std::env::temp_dir().join("dense");
        let pack = ApprovedPack {
            binary: std::env::temp_dir().join("colmap.exe"),
            sha256: "c".repeat(64),
        };
        let budget = Budget {
            host_bytes: 4 << 30,
            device_bytes: 2 << 30,
            scratch_bytes: 8 << 30,
            threads: 2,
        };
        let mut q = Qualification {
            build_sha256: pack.sha256.clone(),
            device: Device::Cuda,
            physical_gpu: "GPU-12345678-1234-1234-1234-123456789abc".into(),
            driver: "fixture".into(),
            max_budget: budget,
            aggregate_limits: true,
            offline: true,
        };
        let mut telemetry = hardware::Snapshot {
            physical_bytes: 16 << 30,
            available_bytes: 12 << 30,
            volume_bytes: 100 << 30,
            free_bytes: 40 << 30,
            logical_cpus: 8,
            gpu: None,
        };
        let make = |q: &Qualification, telemetry| {
            let r = Request {
                scope: &scope,
                proof: &proof,
                worker: &worker,
                pack: &pack,
                qualification: q,
                telemetry,
                budget,
                limits: Limits {
                    timeout: std::time::Duration::from_secs(30),
                    address_space_bytes: 4 << 30,
                    max_file_bytes: 2 << 30,
                    input_bytes: 1 << 20,
                },
                settings: Settings {
                    max_image_side: 1200,
                    source_views: 5,
                    cache_gib: 1,
                    threads: 2,
                },
                cloud: fused_ply::Policy {
                    max_points: 100,
                    max_bytes: 4096,
                    max_abs_coordinate: 100.,
                },
                max_processes: 16,
            };
            admit_gpu(&r)
        };
        assert!(matches!(make(&q, telemetry), Err(DenseError::Unqualified)));
        telemetry.gpu = Some(hardware::Gpu {
            device: Device::Cuda,
            total_bytes: 8 << 30,
            available_bytes: 6 << 30,
            unified_memory: false,
            qualified: true,
        });
        assert!(make(&q, telemetry).is_ok());
        q.offline = false;
        assert!(matches!(make(&q, telemetry), Err(DenseError::Unqualified)));
    }
}
