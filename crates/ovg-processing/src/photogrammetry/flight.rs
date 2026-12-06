//! Trusted host experimental flight orchestration, not a Desktop IPC command.
//! Separate reconstruction and georeferencing gates. No synthetic flat DEM fallback.
use super::{
    autotune, colmap, colmap_model, disk_store, hardware, images, ingest, jpeg_source,
    local_worker, ortho, pipeline,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Unsupported,
    AmbiguousModel,
    Registration,
    Io(std::io::Error),
    Tune(autotune::Error),
    Ingest(ingest::Error),
    Worker(local_worker::Error),
    SparseCuda(super::cuda_candidate::Error),
    Render(pipeline::Error),
    Control(super::control_network::Error),
    Checkpoint,
    Surface(super::cloud_dsm::Error),
    Dense(super::cuda_candidate::Error),
    Fusion(super::cloud_fusion::Error),
    Partition(super::dense_partition::Error),
    WorkerPanic,
    Tsdf(super::tsdf_blocks::Error),
    /// SPEC 100: the "Tối ưu camera" model cannot be densified as written.
    Model(super::colmap_bin::Error),
    /// SPEC 100: the cloud cannot be converted into the product CRS.
    Cloud(super::frame_cloud::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Import,
    Sparse,
    Undistort,
    AwaitAlignment,
    Dense,
    Surface,
    Render,
    Complete,
}
pub struct PreparedFlight {
    root: PathBuf,
    model: local_worker::Prepared,
    plan: autotune::Plan,
    pub input_sha256: String,
    pub model_sha256: String,
    pub registered: usize,
    pub total: usize,
}
fn digest(path: &Path, cap: u64, cancel: &AtomicBool) -> Result<String, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    let mut n = 0u64;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > m.len() {
            return Err(Error::Invalid);
        }
        h.update(&b[..k]);
    }
    if n != m.len() {
        return Err(Error::Invalid);
    }
    Ok(format!("{:x}", h.finalize()))
}
pub(super) fn model_index(root: &Path) -> Result<u32, Error> {
    let mut models = Vec::new();
    for e in fs::read_dir(root.join("sparse"))? {
        let e = e?;
        if !e.file_type()?.is_dir() {
            continue;
        }
        let name = e.file_name();
        let n = name.to_str().ok_or(Error::Invalid)?;
        let i = n.parse::<u32>().map_err(|_| Error::Invalid)?;
        if i.to_string() != n {
            return Err(Error::Invalid);
        }
        if !["cameras.bin", "images.bin", "points3D.bin"]
            .iter()
            .all(|n| {
                fs::symlink_metadata(e.path().join(n))
                    .is_ok_and(|m| m.file_type().is_file() && m.len() > 0)
            })
        {
            return Err(Error::Invalid);
        }
        models.push(i);
        if models.len() > 1 {
            return Err(Error::AmbiguousModel);
        }
    }
    models.pop().ok_or(Error::Registration)
}
pub(super) fn model_digest(
    root: &Path,
    views: &[colmap_model::View],
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let mut h = Sha256::new();
    h.update(b"ovg-prepared-model-v1\0");
    for n in ["cameras.txt", "images.txt", "points3D.txt"] {
        h.update(n.as_bytes());
        h.update(digest(&root.join("model-text").join(n), 256 << 20, cancel)?.as_bytes());
    }
    for n in ["cameras.bin", "images.bin", "points3D.bin"] {
        h.update(n.as_bytes());
        h.update(digest(&root.join("dense/sparse").join(n), 512 << 20, cancel)?.as_bytes());
    }
    let mut total = 0u64;
    let mut names = BTreeSet::new();
    for v in views {
        if !colmap_model::safe_name(&v.name) || !names.insert(&v.name) {
            return Err(Error::Invalid);
        }
        let p = root.join("dense/images").join(&v.name);
        total = total
            .checked_add(fs::symlink_metadata(&p)?.len())
            .ok_or(Error::Limit)?;
        if total > 8 * hardware::GIB {
            return Err(Error::Limit);
        }
        h.update((v.name.len() as u32).to_le_bytes());
        h.update(v.name.as_bytes());
        h.update(digest(&p, 128 << 20, cancel)?.as_bytes());
    }
    Ok(format!("{:x}", h.finalize()))
}
/// Host must provide private fresh root, approved immutable COLMAP pack, real
/// filesystem quota and qualified Linux sandbox. No network/GPU fallback.
pub fn prepare(
    root: &Path,
    paths: &[PathBuf],
    pack: &local_worker::ApprovedPack,
    telemetry: hardware::Snapshot,
    output_pixels: u64,
    ordered_flight: bool,
    timeout: Duration,
    cancel: &AtomicBool,
    progress: impl FnMut(Stage, u64, u64),
) -> Result<PreparedFlight, Error> {
    prepare_with_cuda(
        root,
        paths,
        pack,
        telemetry,
        output_pixels,
        ordered_flight,
        timeout,
        cancel,
        progress,
        None,
    )
}

/// Trusted operator configuration only. No renderer-selected image/device.
pub struct SparseCuda {
    pub image_id: String,
    pub gpu_uuid: String,
}
fn prepare_with_cuda(
    root: &Path,
    paths: &[PathBuf],
    pack: &local_worker::ApprovedPack,
    telemetry: hardware::Snapshot,
    output_pixels: u64,
    ordered_flight: bool,
    timeout: Duration,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
    cuda: Option<&SparseCuda>,
) -> Result<PreparedFlight, Error> {
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported);
    }
    if !root.is_absolute()
        || root.exists()
        || timeout.is_zero()
        || timeout > Duration::from_secs(86400)
        || paths.len() < 2
        || paths.len() > 4096
    {
        return Err(Error::Invalid);
    }
    let stop = || cancel.load(Ordering::Acquire);
    // Inspect before admitting any large copy.
    let header = images::Limits {
        max_header_bytes: 1024 * 1024,
        max_side: 32768,
        max_pixels: 80_000_000,
    };
    let (mut largest, mut bytes) = (
        images::Dimensions {
            width: 0,
            height: 0,
        },
        0u64,
    );
    for path in paths {
        if stop() {
            return Err(Error::Cancelled);
        }
        let m = fs::symlink_metadata(path)?;
        if !m.file_type().is_file() || m.len() == 0 || m.len() > 128 << 20 {
            return Err(Error::Invalid);
        }
        bytes = bytes.checked_add(m.len()).ok_or(Error::Limit)?;
        let mut b = Vec::new();
        File::open(path)?
            .take(header.max_header_bytes as u64)
            .read_to_end(&mut b)?;
        let d = images::jpeg_dimensions(&b, header).map_err(|_| Error::Invalid)?;
        largest.width = largest.width.max(d.width);
        largest.height = largest.height.max(d.height);
    }
    let plan = autotune::plan(
        telemetry,
        autotune::Workload {
            images: paths.len() as u32,
            largest,
            input_bytes: bytes,
            output_pixels,
            ordered_flight,
        },
    )
    .map_err(Error::Tune)?;
    let started = Instant::now();
    progress(Stage::Import, 0, bytes);
    let entries = ingest::stage_jpeg_controlled(
        root,
        paths,
        ingest::Policy {
            max_files: 4096,
            max_file_bytes: 128 << 20,
            max_total_bytes: bytes,
            header,
        },
        stop,
        |_, b| progress(Stage::Import, b, bytes),
    )
    .map_err(Error::Ingest)?;
    if entries
        .iter()
        .any(|e| e.dimensions.width > largest.width || e.dimensions.height > largest.height)
    {
        return Err(Error::Invalid);
    }
    let input =
        ingest::verify_staged(root, paths.len() as u32, bytes, stop).map_err(Error::Ingest)?;
    let limits = || -> Result<local_worker::Limits, Error> {
        let remaining = timeout
            .checked_sub(started.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or(Error::Limit)?;
        Ok(local_worker::Limits {
            timeout: remaining,
            address_space_bytes: plan.admission.budget.host_bytes,
            max_file_bytes: plan.admission.budget.scratch_bytes.min(16 * hardware::GIB),
            input_bytes: bytes,
        })
    };
    // Extraction, matching and mapping; each engine reports finished steps.
    progress(Stage::Sparse, 0, 3);
    if let Some(cuda) = cuda {
        let budget = plan.admission.budget;
        let l = limits()?;
        let mut config = plan.sparse.clone();
        config.device = super::Device::Cuda;
        config.gpu_index = Some(0);
        let policy = super::cuda_candidate::Policy {
            image_id: cuda.image_id.clone(),
            gpu_uuid: cuda.gpu_uuid.clone(),
            host_bytes: budget.host_bytes,
            threads: budget.threads,
            timeout: l.timeout,
            max_input_bytes: l.input_bytes,
            cloud: super::fused_ply::Policy {
                max_points: 100_000_000,
                max_bytes: l.max_file_bytes,
                max_abs_coordinate: 1e7,
            },
        };
        super::cuda_candidate::run_sparse(root, &config, &input, &policy, stop, |n, t| {
            progress(Stage::Sparse, n, t)
        })
        .map_err(|error| match error {
            super::cuda_candidate::Error::Cancelled => Error::Cancelled,
            super::cuda_candidate::Error::Unsupported => Error::Unsupported,
            error => Error::SparseCuda(error),
        })?;
    } else {
        local_worker::sparse(root, pack, &plan.sparse, limits()?, &input, stop, |n, t| {
            progress(Stage::Sparse, n, t)
        })
        .map_err(Error::Worker)?;
    }
    let index = model_index(root)?;
    progress(Stage::Undistort, 0, 2);
    let model = local_worker::prepare_ortho(
        root,
        pack,
        &plan.sparse,
        limits()?,
        &input,
        index,
        stop,
        |n, t| progress(Stage::Undistort, n, t),
    )
    .map_err(Error::Worker)?;
    let registered = model.views.len();
    if registered * 100 < paths.len() * 95 {
        return Err(Error::Registration);
    }
    let model_sha256 = model_digest(root, &model.views, cancel)?;
    if stop() {
        return Err(Error::Cancelled);
    }
    progress(Stage::AwaitAlignment, registered as u64, paths.len() as u64);
    Ok(PreparedFlight {
        root: root.to_path_buf(),
        model,
        plan,
        input_sha256: input,
        model_sha256,
        registered,
        total: paths.len(),
    })
}
/// Reconstruct from an already staged project dataset, retaining a separate
/// worker snapshot. Source manifest is verified before and after reconstruction.
pub fn prepare_staged(
    input: &Path,
    expected: &str,
    count: u32,
    bytes: u64,
    root: &Path,
    pack: &local_worker::ApprovedPack,
    telemetry: hardware::Snapshot,
    ordered: bool,
    timeout: Duration,
    cancel: &AtomicBool,
    progress: impl FnMut(Stage, u64, u64),
) -> Result<PreparedFlight, Error> {
    prepare_staged_with_cuda(
        input, expected, count, bytes, root, pack, telemetry, ordered, timeout, cancel, progress,
        None,
    )
}
pub fn prepare_staged_with_cuda(
    input: &Path,
    expected: &str,
    count: u32,
    bytes: u64,
    root: &Path,
    pack: &local_worker::ApprovedPack,
    telemetry: hardware::Snapshot,
    ordered: bool,
    timeout: Duration,
    cancel: &AtomicBool,
    progress: impl FnMut(Stage, u64, u64),
    cuda: Option<&SparseCuda>,
) -> Result<PreparedFlight, Error> {
    if !input.is_absolute()
        || !root.is_absolute()
        || root.starts_with(input)
        || !super::digest(expected)
        || !(2..=4096).contains(&count)
        || bytes == 0
        || bytes > 8 * hardware::GIB
    {
        return Err(Error::Invalid);
    }
    let stop = || cancel.load(Ordering::Acquire);
    if !fs::symlink_metadata(input.join("images"))?
        .file_type()
        .is_dir()
    {
        return Err(Error::Invalid);
    }
    if ingest::verify_staged(input, count, bytes, stop).map_err(Error::Ingest)? != expected {
        return Err(Error::Invalid);
    }
    let paths: Vec<_> = (1..=count)
        .map(|i| input.join("images").join(format!("image_{i:06}.jpg")))
        .collect();
    let f = prepare_with_cuda(
        root, &paths, pack, telemetry, 16_000_000, ordered, timeout, cancel, progress, cuda,
    )?;
    if f.input_sha256 != expected
        || ingest::verify_staged(input, count, bytes, stop).map_err(Error::Ingest)? != expected
    {
        return Err(Error::Invalid);
    }
    Ok(f)
}
/// Alignment and external DEM must be independently qualified in the same metric
/// CRS and bound to this exact reconstructed model by the trusted host.
pub struct AlignedSurface {
    pub model_sha256: String,
    pub alignment: colmap_model::Alignment,
    pub dem: PathBuf,
    pub dem_sha256: String,
    pub grid: ortho::Grid,
    pub epsg: u16,
    pub footprints: BTreeMap<String, super::tiles::Window>,
}
pub fn render(
    flight: &PreparedFlight,
    s: &AlignedSurface,
    output: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(Stage, u64, u64),
) -> Result<pipeline::ResultSummary, Error> {
    render_views(
        flight,
        s,
        &flight.model.views,
        None,
        output,
        cancel,
        progress,
    )
}
/// `render` with the views of another model of the same undistorted images. With
/// `ground` the views are in its frame and `s.alignment` is the identity.
fn render_views(
    flight: &PreparedFlight,
    s: &AlignedSurface,
    views: &[colmap_model::View],
    ground: Option<&ortho::Ground>,
    output: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<pipeline::ResultSummary, Error> {
    if !output.is_absolute()
        || output.exists()
        || s.model_sha256 != flight.model_sha256
        || !((32601..=32660).contains(&s.epsg) || (32701..=32760).contains(&s.epsg))
        || !super::digest(&s.dem_sha256)
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(s.grid.width) * u64::from(s.grid.height);
    if n == 0
        || n > 64_000_000
        || n.checked_mul(4).ok_or(Error::Limit)? > flight.plan.render.output_bytes
    {
        return Err(Error::Limit);
    }
    if !s.dem.is_absolute()
        || fs::symlink_metadata(&s.dem)?.len() != n * 4
        || digest(&s.dem, n * 4, cancel)? != s.dem_sha256
        || model_digest(&flight.root, &flight.model.views, cancel)? != flight.model_sha256
    {
        return Err(Error::Invalid);
    }
    // Current adapter decodes full JPEGs and trusts conservative footprints.
    // Until the host has verified those footprints, it should pass an empty map.
    let mut src = jpeg_source::Source::from_model(
        &flight.model.images,
        s.dem.clone(),
        s.grid.width,
        s.grid.height,
        views,
        s.alignment,
        &s.footprints,
        jpeg_source::Policy {
            max_compressed_bytes: 128 << 20,
            max_decode_bytes: flight.plan.decode_bytes,
            cache_bytes: flight.plan.cache_bytes,
            header: images::Limits {
                max_header_bytes: 1024 * 1024,
                max_side: 16384,
                max_pixels: 80_000_000,
            },
        },
    )
    .map_err(Error::Render)?;
    if let Some(g) = ground {
        src = src.with_ground(g.clone());
    }
    fs::create_dir(output)?;
    let store =
        disk_store::Store::open(output).map_err(|e| Error::Render(pipeline::Error::Store(e)))?;
    progress(Stage::Render, 0, 0);
    let q = pipeline::run_controlled(
        &mut src,
        &store,
        0,
        "preview",
        s.grid,
        s.epsg,
        flight.plan.render,
        || cancel.load(Ordering::Acquire),
        |n, t| progress(Stage::Render, n as u64, t as u64),
    )
    .map_err(Error::Render)?;
    progress(Stage::Complete, q.tiles as u64, q.tiles as u64);
    Ok(q)
}

/// GCP pixels refer to the *undistorted* prepared images, not original JPEGs.
/// Target coordinates and vertical datum are supplied by the survey host.
#[derive(Debug, Clone, Copy)]
pub struct ImageMark {
    pub view_id: u32,
    pub pixel: [f64; 2],
    pub sigma_px: f64,
}
pub struct GroundMark<'a> {
    pub id: &'a str,
    pub role: super::control_network::Role,
    pub target: [f64; 3],
    pub sigma_m: f64,
    pub images: &'a [ImageMark],
}
pub struct QualifiedAlignment {
    model_sha256: String,
    alignment: colmap_model::Alignment,
    epsg: u16,
    vertical_datum: String,
    pub report: super::control_network::Report,
}
impl QualifiedAlignment {
    /// Provenance of the solved local-to-metric transform.
    pub fn model_sha256(&self) -> &str {
        &self.model_sha256
    }
    pub fn epsg(&self) -> u16 {
        self.epsg
    }
    pub fn vertical_datum(&self) -> &str {
        &self.vertical_datum
    }
    /// The solved similarity, read-only.
    pub fn transform(&self) -> colmap_model::Alignment {
        self.alignment
    }
}
pub fn qualify_alignment(
    flight: &PreparedFlight,
    expected_model: &str,
    epsg: u16,
    vertical_datum: &str,
    marks: &[GroundMark<'_>],
    policy: super::control_network::Policy,
    cancel: &AtomicBool,
) -> Result<QualifiedAlignment, Error> {
    qualify_model(
        &flight.root,
        &flight.model,
        &flight.model_sha256,
        expected_model,
        epsg,
        vertical_datum,
        marks,
        policy,
        cancel,
    )
}
/// Undistorted views of a COLMAP text model folder (`cameras.txt`, `images.txt`),
/// size-capped, with the SHA-256 of exactly the text parsed; a camera with
/// distortion is refused.
pub fn text_views(
    dir: &Path,
    max_images: usize,
) -> Result<(Vec<colmap_model::View>, String), Error> {
    let read = |name: &str, cap: u64| -> Result<String, Error> {
        let path = dir.join(name);
        let m = fs::symlink_metadata(&path)?;
        if !m.file_type().is_file() || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut s = String::new();
        File::open(path)?.take(cap + 1).read_to_string(&mut s)?;
        if s.len() as u64 != m.len() {
            return Err(Error::Invalid);
        }
        Ok(s)
    };
    let cameras = read("cameras.txt", 16 << 20)?;
    let images = read("images.txt", 128 << 20)?;
    let mut h = Sha256::new();
    h.update(b"ovg-model-text-v1\0");
    for s in [&cameras, &images] {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    }
    let views = colmap_model::parse(&cameras, &images, max_images).map_err(|_| Error::Invalid)?;
    Ok((views, format!("{:x}", h.finalize())))
}
/// Reopen a verified persisted camera model without rerunning sparse reconstruction.
/// Input identity is supplied by the existing trusted sparse receipt.
pub fn reopen_model(
    root: &Path,
    expected_model: &str,
    registered: usize,
    cancel: &AtomicBool,
) -> Result<local_worker::Prepared, Error> {
    if !root.is_absolute() || !super::digest(expected_model) || !(2..=4096).contains(&registered) {
        return Err(Error::Invalid);
    }
    for rel in ["", "model-text", "dense", "dense/images", "dense/sparse"] {
        if !fs::symlink_metadata(root.join(rel))?.file_type().is_dir() {
            return Err(Error::Invalid);
        }
    }
    let (views, _) = text_views(&root.join("model-text"), registered)?;
    if views.len() != registered || model_digest(root, &views, cancel)? != expected_model {
        return Err(Error::Invalid);
    }
    Ok(local_worker::Prepared {
        images: root.join("dense/images"),
        views,
    })
}
/// Rebuild only the resource plan from live telemetry, not the sparse model.
/// The complete staged input and registered model are independently rehashed.
pub fn reopen_saved_flight(
    root: &Path,
    input_sha: &str,
    model_sha: &str,
    registered: usize,
    total: u32,
    bytes: u64,
    telemetry: hardware::Snapshot,
    output_pixels: u64,
    cancel: &AtomicBool,
) -> Result<PreparedFlight, Error> {
    if !super::digest(input_sha)
        || !(2..=4096).contains(&total)
        || registered > total as usize
        || registered * 100 < total as usize * 95
        || bytes == 0
        || bytes > 8 * hardware::GIB
    {
        return Err(Error::Invalid);
    }
    if !fs::symlink_metadata(root.join("images"))?
        .file_type()
        .is_dir()
    {
        return Err(Error::Invalid);
    }
    let stop = || cancel.load(Ordering::Acquire);
    if ingest::verify_staged(root, total, bytes, stop).map_err(Error::Ingest)? != input_sha {
        return Err(Error::Invalid);
    }
    let model = reopen_model(root, model_sha, registered, cancel)?;
    let mut largest = images::Dimensions {
        width: 0,
        height: 0,
    };
    for v in &model.views {
        largest.width = largest.width.max(v.width);
        largest.height = largest.height.max(v.height);
    }
    let plan = autotune::plan(
        telemetry,
        autotune::Workload {
            images: total,
            largest,
            input_bytes: bytes,
            output_pixels,
            ordered_flight: true,
        },
    )
    .map_err(Error::Tune)?;
    Ok(PreparedFlight {
        root: root.to_owned(),
        model,
        plan,
        input_sha256: input_sha.to_owned(),
        model_sha256: model_sha.to_owned(),
        registered,
        total: total as usize,
    })
}
pub fn resource_budget(flight: &PreparedFlight) -> super::Budget {
    flight.plan.admission.budget
}
pub fn qualify_saved_model(
    root: &Path,
    expected_model: &str,
    registered: usize,
    epsg: u16,
    vertical_datum: &str,
    marks: &[GroundMark<'_>],
    policy: super::control_network::Policy,
    cancel: &AtomicBool,
) -> Result<QualifiedAlignment, Error> {
    let model = reopen_model(root, expected_model, registered, cancel)?;
    qualify_model(
        root,
        &model,
        expected_model,
        expected_model,
        epsg,
        vertical_datum,
        marks,
        policy,
        cancel,
    )
}
fn qualify_model(
    root: &Path,
    model: &local_worker::Prepared,
    model_sha: &str,
    expected_model: &str,
    epsg: u16,
    vertical_datum: &str,
    marks: &[GroundMark<'_>],
    policy: super::control_network::Policy,
    cancel: &AtomicBool,
) -> Result<QualifiedAlignment, Error> {
    use super::{control_network, gcp};
    if expected_model != model_sha
        || !((32601..=32660).contains(&epsg) || (32701..=32760).contains(&epsg))
        || vertical_datum.trim().is_empty()
        || vertical_datum.len() > 128
        || vertical_datum.chars().any(char::is_control)
        || marks.len() > 512
        || policy.min_controls < 3
        || policy.min_checks < 3
    {
        return Err(Error::Invalid);
    }
    if model_digest(root, &model.views, cancel)? != model_sha {
        return Err(Error::Invalid);
    }
    let views: BTreeMap<_, _> = model.views.iter().map(|v| (v.id, v)).collect();
    if views.len() != model.views.len() {
        return Err(Error::Invalid);
    }
    let mut observations = Vec::with_capacity(marks.len());
    let mut total = 0usize;
    for m in marks {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if m.images.len() < 2 || m.images.len() > 64 {
            return Err(Error::Invalid);
        }
        total = total.checked_add(m.images.len()).ok_or(Error::Limit)?;
        if total > 16384 {
            return Err(Error::Limit);
        }
        super::preview::lonlat(epsg, m.target[0], m.target[1]).map_err(|_| Error::Invalid)?;
        let mut seen = BTreeSet::new();
        let mut obs = Vec::new();
        for o in m.images {
            let v = views.get(&o.view_id).ok_or(Error::Invalid)?;
            if !seen.insert(o.view_id)
                || !o.pixel.iter().all(|v| v.is_finite())
                || o.pixel[0] < 0.
                || o.pixel[1] < 0.
                || o.pixel[0] >= f64::from(v.width)
                || o.pixel[1] >= f64::from(v.height)
                || !o.sigma_px.is_finite()
                || o.sigma_px <= 0.
            {
                return Err(Error::Invalid);
            }
            obs.push(gcp::Observation {
                camera_id: o.view_id,
                camera: v.camera,
                pixel: o.pixel,
                sigma_px: o.sigma_px,
            });
        }
        observations.push(obs);
    }
    let input: Vec<_> = marks
        .iter()
        .zip(&observations)
        .map(|(m, o)| control_network::Mark {
            id: m.id,
            role: m.role,
            target: m.target,
            sigma_m: m.sigma_m,
            observations: o,
        })
        .collect();
    let report = control_network::align(&input, policy).map_err(Error::Control)?;
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if !report.passed {
        return Err(Error::Checkpoint);
    }
    Ok(QualifiedAlignment {
        model_sha256: model_sha.to_owned(),
        alignment: report.alignment,
        epsg,
        vertical_datum: vertical_datum.to_owned(),
        report,
    })
}
/// Host-issued provenance must bind the fused cloud to the same local frame,
/// model hash and vertical datum; a matching digest alone cannot prove geometry.
/// Export a verified cloud in the qualified local camera frame. The
/// fingerprint binds the registered model, not a claim about vertical accuracy.
/// `alignment` is a qualified GCP transform, or the shift of a cloud already in
/// the product CRS (SPEC 100).
pub fn verified_cloud_dtm(
    alignment: colmap_model::Alignment,
    cloud: &Path,
    expected_sha: &str,
    grid: ortho::Grid,
    policy: super::cloud_dsm::Policy,
    ground: super::pmf::Policy,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<super::cloud_dsm::Receipt, Error> {
    if !super::digest(expected_sha)
        || digest(cloud, policy.cloud.max_bytes, cancel)? != expected_sha
    {
        return Err(Error::Invalid);
    }
    let r = super::cloud_dsm::build_pmf_dtm(
        File::open(cloud)?,
        out,
        grid,
        alignment,
        policy,
        ground,
        || cancel.load(Ordering::Acquire),
    )
    .map_err(Error::Surface)?;
    if digest(cloud, policy.cloud.max_bytes, cancel)? != expected_sha
        || cancel.load(Ordering::Acquire)
    {
        let _ = fs::remove_file(out);
        return Err(Error::Invalid);
    }
    Ok(r)
}
pub fn cloud_fingerprint(path: &Path, cap: u64, cancel: &AtomicBool) -> Result<String, Error> {
    digest(path, cap, cancel)
}
pub struct CloudInput<'a> {
    pub path: &'a Path,
    pub sha256: &'a str,
    pub model_sha256: &'a str,
}
pub struct DsmProduct {
    pub surface: AlignedSurface,
    pub receipt: super::cloud_dsm::Receipt,
    pub vertical_datum: String,
}
pub fn derive_dsm(
    flight: &PreparedFlight,
    aligned: &QualifiedAlignment,
    cloud: CloudInput<'_>,
    grid: ortho::Grid,
    policy: super::cloud_dsm::Policy,
    output: &Path,
    cancel: &AtomicBool,
) -> Result<DsmProduct, Error> {
    if aligned.model_sha256 != flight.model_sha256
        || cloud.model_sha256 != flight.model_sha256
        || !super::digest(cloud.sha256)
        || !cloud.path.is_absolute()
        || !output.is_absolute()
        || output.exists()
        || policy.max_work_bytes > flight.plan.admission.budget.host_bytes / 2
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(grid.width) * u64::from(grid.height);
    if n == 0
        || n > 16_000_000
        || n.checked_mul(4).ok_or(Error::Limit)? > flight.plan.render.output_bytes
    {
        return Err(Error::Limit);
    }
    if digest(cloud.path, policy.cloud.max_bytes, cancel)? != cloud.sha256
        || model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256
    {
        return Err(Error::Invalid);
    }
    // The staging directory is fresh and private. No result becomes visible at
    // the requested path before the input is rechecked.
    let parent = output.parent().ok_or(Error::Invalid)?;
    let stage = parent.join(format!(".flight-dsm-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&stage)?;
    let temp = stage.join("dem.raw");
    let result = (|| {
        let receipt = super::cloud_dsm::build(
            File::open(cloud.path)?,
            &temp,
            grid,
            aligned.alignment,
            policy,
            || cancel.load(Ordering::Acquire),
        )
        .map_err(Error::Surface)?;
        if digest(cloud.path, policy.cloud.max_bytes, cancel)? != cloud.sha256 {
            return Err(Error::Invalid);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        fs::hard_link(&temp, output)?;
        Ok(DsmProduct {
            surface: AlignedSurface {
                model_sha256: aligned.model_sha256.clone(),
                alignment: aligned.alignment,
                dem: output.to_path_buf(),
                dem_sha256: receipt.sha256.clone(),
                grid,
                epsg: aligned.epsg,
                footprints: BTreeMap::new(),
            },
            receipt,
            vertical_datum: aligned.vertical_datum.clone(),
        })
    })();
    let _ = fs::remove_dir_all(&stage);
    result
}

/// Copy a bounded immutable model artifact to a fresh worker snapshot and
/// compare actual byte digests. No hardlinks into writable provider staging.
fn copy_model(src: &Path, dst: &Path, remaining: u64, cancel: &AtomicBool) -> Result<u64, Error> {
    use std::io::Write;
    let m = fs::symlink_metadata(src)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > remaining {
        return Err(Error::Limit);
    }
    let mut f = File::open(src)?;
    let mut o = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;
    let (mut n, mut h) = (0u64, Sha256::new());
    let mut b = [0; 65536];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n = n.checked_add(k as u64).ok_or(Error::Limit)?;
        if n > m.len() {
            return Err(Error::Invalid);
        }
        o.write_all(&b[..k])?;
        h.update(&b[..k]);
    }
    o.sync_all()?;
    drop(o);
    if n != m.len() || format!("{:x}", h.finalize()) != digest(src, remaining, cancel)? {
        return Err(Error::Invalid);
    }
    Ok(n)
}
pub struct DenseProduct {
    pub dsm: DsmProduct,
    pub cloud: super::fused_ply::Summary,
    pub mosaic: pipeline::ResultSummary,
}
fn dense_error(error: super::cuda_candidate::Error) -> Error {
    match error {
        super::cuda_candidate::Error::Cancelled => Error::Cancelled,
        error => Error::Dense(error),
    }
}

/// Experimental host-only end-to-end GPU route after GCP qualification.
/// All three output paths must be fresh, on host-quota-backed private storage.
/// The caller owns partial-job cleanup. Successful intermediate DSM is retained
/// if the subsequent orthomosaic stage fails; no final mosaic receipt is issued.
pub fn reconstruct_dense(
    flight: &PreparedFlight,
    aligned: &QualifiedAlignment,
    worker: &Path,
    dem: &Path,
    output: &Path,
    grid: ortho::Grid,
    gpu: &super::cuda_candidate::Policy,
    source_views: u16,
    cache_gib: u16,
    surface_policy: super::cloud_dsm::Policy,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<DenseProduct, Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported);
    }
    if aligned.model_sha256 != flight.model_sha256
        || !worker.is_absolute()
        || worker.exists()
        || !dem.is_absolute()
        || dem.exists()
        || !output.is_absolute()
        || output.exists()
        || dem == output
        || worker.starts_with(&flight.root)
        || dem.starts_with(worker)
        || output.starts_with(worker)
        || gpu.host_bytes > flight.plan.admission.budget.host_bytes
        || gpu.threads > flight.plan.admission.budget.threads
        || gpu.max_input_bytes > flight.plan.admission.budget.scratch_bytes
        || gpu.cloud.max_bytes > flight.plan.admission.budget.scratch_bytes
        || surface_policy.max_work_bytes > flight.plan.admission.budget.host_bytes / 2
    {
        return Err(Error::Invalid);
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    fs::create_dir(worker)?;
    for n in ["images", "sparse", "dense", "dense/images", "dense/sparse"] {
        fs::create_dir(worker.join(n))?;
    }
    let mut bytes = 0u64;
    let mut names = Vec::with_capacity(flight.registered);
    for v in &flight.model.views {
        let rel = PathBuf::from("dense/images").join(&v.name);
        bytes += copy_model(
            &flight.root.join(&rel),
            &worker.join(&rel),
            gpu.max_input_bytes - bytes,
            cancel,
        )?;
        names.push(v.name.clone());
    }
    for n in ["cameras.bin", "images.bin", "points3D.bin"] {
        let rel = PathBuf::from("dense/sparse").join(n);
        bytes += copy_model(
            &flight.root.join(&rel),
            &worker.join(&rel),
            gpu.max_input_bytes - bytes,
            cancel,
        )?;
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    let cfg = colmap::Config {
        image_count: flight.registered as u32,
        max_image_side: flight.plan.sparse.max_image_side,
        threads: gpu.threads,
        device: super::Device::Cuda,
        gpu_index: Some(0),
        pairing: flight.plan.sparse.pairing,
    };
    // Depth maps and fusion; the provider reports finished steps.
    progress(Stage::Dense, 0, 2);
    let cloud = super::cuda_candidate::run_prepared(
        worker,
        &cfg,
        source_views,
        cache_gib,
        gpu,
        &names,
        || cancel.load(Ordering::Acquire),
        |n, t| progress(Stage::Dense, n, t),
    )
    .map_err(dense_error)?;
    // Recheck the worker input snapshot before trusting its output frame.
    for v in &flight.model.views {
        let rel = PathBuf::from("dense/images").join(&v.name);
        if digest(&worker.join(&rel), gpu.max_input_bytes, cancel)?
            != digest(&flight.root.join(&rel), gpu.max_input_bytes, cancel)?
        {
            return Err(Error::Invalid);
        }
    }
    for n in ["cameras.bin", "images.bin", "points3D.bin"] {
        let rel = PathBuf::from("dense/sparse").join(n);
        if digest(&worker.join(&rel), gpu.max_input_bytes, cancel)?
            != digest(&flight.root.join(&rel), gpu.max_input_bytes, cancel)?
        {
            return Err(Error::Invalid);
        }
    }
    let ply = worker.join("dense/fused.ply");
    let sha = digest(&ply, gpu.cloud.max_bytes, cancel)?;
    progress(Stage::Surface, 0, 1);
    let dsm = derive_dsm(
        flight,
        aligned,
        CloudInput {
            path: &ply,
            sha256: &sha,
            model_sha256: &aligned.model_sha256,
        },
        grid,
        surface_policy,
        dem,
        cancel,
    )?;
    let mosaic = render(flight, &dsm.surface, output, cancel, &mut progress)?;
    Ok(DenseProduct { dsm, cloud, mosaic })
}

/// SPEC 100 slice 2b/2c: dense cloud, DSM and preview of a "Tối ưu camera" run.
/// Its PINHOLE model (local east/north/up) replaces the flight's `dense/sparse`
/// over the same undistorted images. The fused cloud is converted point by point
/// into `ground.crs` and written to `cloud_out` relative to the returned
/// alignment offset; the DSM on `grid` is built from it, and the preview maps
/// every grid point back into the run's cameras. The product CRS must be UTM,
/// like every other preview. The caller owns cleanup of all four paths on failure.
pub fn reconstruct_dense_optimized(
    flight: &PreparedFlight,
    model_text: &Path,
    ground: &ortho::Ground,
    worker: &Path,
    cloud_out: &Path,
    dem: &Path,
    output: &Path,
    grid: ortho::Grid,
    gpu: &super::cuda_candidate::Policy,
    source_views: u16,
    cache_gib: u16,
    surface_policy: super::cloud_dsm::Policy,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<OptimizedDense, Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported);
    }
    let budget = flight.plan.admission.budget;
    let epsg = u16::try_from(ground.crs.epsg).map_err(|_| Error::Invalid)?;
    if !worker.is_absolute()
        || worker.exists()
        || !cloud_out.is_absolute()
        || cloud_out.exists()
        || !dem.is_absolute()
        || dem.exists()
        || !output.is_absolute()
        || output.exists()
        || dem == output
        || cloud_out == dem
        || cloud_out == output
        || worker.starts_with(&flight.root)
        || [cloud_out, dem, output]
            .iter()
            .any(|p| p.starts_with(worker) || p.starts_with(&flight.root))
        || !((32601..=32660).contains(&epsg) || (32701..=32760).contains(&epsg))
        || gpu.host_bytes > budget.host_bytes
        || gpu.threads > budget.threads
        || gpu.max_input_bytes > budget.scratch_bytes
        || gpu.cloud.max_bytes > budget.scratch_bytes
        || surface_policy.max_work_bytes > budget.host_bytes / 2
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(grid.width) * u64::from(grid.height);
    if n == 0
        || n > 16_000_000
        || n.checked_mul(4).ok_or(Error::Limit)? > flight.plan.render.output_bytes
    {
        return Err(Error::Limit);
    }
    fs::create_dir(worker)?;
    for n in ["images", "sparse", "dense", "dense/images", "dense/sparse"] {
        fs::create_dir(worker.join(n))?;
    }
    let model = super::colmap_bin::text_to_binary(model_text, &worker.join("dense/sparse"))
        .map_err(Error::Model)?;
    let (views, cameras_sha256) = text_views(model_text, model.images.len())?;
    // Only images of the flight's registered, undistorted set may be densified.
    let known: std::collections::BTreeSet<&str> =
        flight.model.views.iter().map(|v| v.name.as_str()).collect();
    if model.images.len() < 2
        || views.len() != model.images.len()
        || model.images.iter().any(|n| !known.contains(n.as_str()))
    {
        return Err(Error::Invalid);
    }
    let mut bytes = 0u64;
    for n in &model.images {
        let rel = PathBuf::from("dense/images").join(n);
        bytes += copy_model(
            &flight.root.join(&rel),
            &worker.join(&rel),
            gpu.max_input_bytes - bytes,
            cancel,
        )?;
    }
    let cfg = colmap::Config {
        image_count: model.images.len() as u32,
        max_image_side: flight.plan.sparse.max_image_side,
        threads: gpu.threads,
        device: super::Device::Cuda,
        gpu_index: Some(0),
        pairing: flight.plan.sparse.pairing,
    };
    progress(Stage::Dense, 0, 2);
    let cloud = super::cuda_candidate::run_prepared(
        worker,
        &cfg,
        source_views,
        cache_gib,
        gpu,
        &model.images,
        || cancel.load(Ordering::Acquire),
        |n, t| progress(Stage::Dense, n, t),
    )
    .map_err(dense_error)?;
    // Recheck the worker input snapshot before trusting its output frame.
    for n in &model.images {
        let rel = PathBuf::from("dense/images").join(n);
        if digest(&worker.join(&rel), gpu.max_input_bytes, cancel)?
            != digest(&flight.root.join(&rel), gpu.max_input_bytes, cancel)?
        {
            return Err(Error::Invalid);
        }
    }
    progress(Stage::Surface, 0, 1);
    let geoid = ground.geoid.as_deref().map(super::georef_io::Geoid::grid);
    let (alignment, converted) = super::frame_cloud::to_product_crs(
        File::open(worker.join("dense/fused.ply"))?,
        cloud_out,
        &ground.frame,
        ground.crs,
        geoid.as_ref(),
        gpu.cloud,
        || cancel.load(Ordering::Acquire),
    )
    .map_err(|e| match e {
        super::frame_cloud::Error::Cloud(super::fused_ply::Error::Cancelled) => Error::Cancelled,
        e => Error::Cloud(e),
    })?;
    let sha256 = digest(cloud_out, gpu.cloud.max_bytes, cancel)?;
    let dsm = super::cloud_dsm::build(
        File::open(cloud_out)?,
        dem,
        grid,
        alignment,
        surface_policy,
        || cancel.load(Ordering::Acquire),
    )
    .map_err(Error::Surface)?;
    if digest(cloud_out, gpu.cloud.max_bytes, cancel)? != sha256 {
        return Err(Error::Invalid);
    }
    let surface = AlignedSurface {
        model_sha256: flight.model_sha256.clone(),
        alignment: colmap_model::Alignment::translation([0.; 3]),
        dem: dem.to_path_buf(),
        dem_sha256: dsm.sha256.clone(),
        grid,
        epsg,
        footprints: BTreeMap::new(),
    };
    let mosaic = render_views(
        flight,
        &surface,
        &views,
        Some(ground),
        output,
        cancel,
        &mut progress,
    )?;
    Ok(OptimizedDense {
        cloud,
        converted,
        alignment,
        sha256,
        images: model.images.len(),
        cameras_sha256,
        dsm,
        mosaic,
    })
}
pub struct OptimizedDense {
    /// Fused cloud in the run's local frame, as the dense worker reported it.
    pub cloud: super::fused_ply::Summary,
    /// The same points in the product CRS, minus `alignment.offset`.
    pub converted: super::fused_ply::Summary,
    /// Translation only: products read the converted cloud through it.
    pub alignment: colmap_model::Alignment,
    pub sha256: String,
    pub images: usize,
    /// `text_views` digest of the run's cameras the cloud and preview were made with.
    pub cameras_sha256: String,
    /// DSM on the requested grid, in the product CRS.
    pub dsm: super::cloud_dsm::Receipt,
    pub mosaic: pipeline::ResultSummary,
}

/// Local multi-GPU clustered dense route with common camera registration.
/// Host must hold exclusive device leases, immutable flight snapshot, quota-backed
/// worker roots and independently reconcile orphan containers. Failed staging is
/// retained for inspection; do not delete/reuse a possibly active worker root.
#[cfg(target_os = "linux")]
pub fn reconstruct_clustered_cloud(
    flight: &PreparedFlight,
    aligned: &QualifiedAlignment,
    ordered_names: &[String],
    neighbors: &BTreeMap<String, Vec<String>>,
    partition: super::dense_partition::Policy,
    gpus: &[super::cuda_candidate::Policy],
    cache_gib: u16,
    work: &Path,
    cloud_out: &Path,
    fusion: super::cloud_fusion::Policy,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<super::cloud_fusion::Receipt, Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if aligned.model_sha256 != flight.model_sha256
        || gpus.is_empty()
        || gpus.len() > 8
        || !work.is_absolute()
        || work.exists()
        || !cloud_out.is_absolute()
        || cloud_out.exists()
        || cloud_out.starts_with(work)
        || work.starts_with(&flight.root)
        || cloud_out.starts_with(&flight.root)
        || flight.registered != ordered_names.len()
    {
        return Err(Error::Invalid);
    }
    let expected: BTreeSet<_> = flight.model.views.iter().map(|v| v.name.as_str()).collect();
    let actual: BTreeSet<_> = ordered_names.iter().map(String::as_str).collect();
    if expected != actual || actual.len() != ordered_names.len() {
        return Err(Error::Invalid);
    }
    let clusters = super::dense_partition::plan(ordered_names, neighbors, partition)
        .map_err(Error::Partition)?;
    let budget = flight.plan.admission.budget;
    let mut devices = BTreeSet::new();
    let (mut ram, mut threads, mut per_cluster) = (0u64, 0u32, 0u64);
    for gpu in gpus {
        if !devices.insert(gpu.gpu_uuid.to_ascii_lowercase())
            || gpu.image_id != gpus[0].image_id
            || u64::from(cache_gib) * (1 << 30) > gpu.host_bytes / 2
        {
            return Err(Error::Invalid);
        }
        ram = ram.checked_add(gpu.host_bytes).ok_or(Error::Limit)?;
        threads = threads
            .checked_add(u32::from(gpu.threads))
            .ok_or(Error::Limit)?;
        per_cluster = per_cluster.max(
            gpu.max_input_bytes
                .checked_add(gpu.cloud.max_bytes)
                .ok_or(Error::Limit)?,
        );
    }
    // Conservative reservation for retained per-cluster snapshots and cloud files.
    // Intermediate depth maps are scene dependent and need a host disk quota.
    let disk = per_cluster
        .checked_mul(clusters.len() as u64)
        .and_then(|v| v.checked_add(fusion.max_scratch_bytes))
        .and_then(|v| v.checked_add(fusion.max_output_bytes))
        .ok_or(Error::Limit)?;
    if ram
        .checked_add(16 << 20)
        .is_none_or(|n| n > budget.host_bytes)
        || threads > u32::from(budget.threads)
        || disk > budget.scratch_bytes
        || fusion.max_work_bytes > budget.host_bytes / 2
    {
        return Err(Error::Limit);
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    let mut files = Vec::new();
    for name in ordered_names {
        files.push(PathBuf::from("dense/images").join(name));
    }
    for name in ["cameras.bin", "images.bin", "points3D.bin"] {
        files.push(PathBuf::from("dense/sparse").join(name));
    }
    let mut hashes = BTreeMap::new();
    let max_input = gpus
        .iter()
        .map(|g| g.max_input_bytes)
        .max()
        .ok_or(Error::Invalid)?;
    for rel in &files {
        hashes.insert(
            rel.clone(),
            digest(&flight.root.join(rel), max_input, cancel)?,
        );
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    fs::create_dir(work)?;
    let total = clusters.len() as u64;
    let mut inputs = Vec::new();
    progress(Stage::Dense, 0, total);
    for batch in clusters.chunks(gpus.len()) {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut roots = Vec::new();
        for (cluster, gpu) in batch.iter().zip(gpus) {
            let root = work.join(format!("cluster-{:08}", cluster.id));
            fs::create_dir(&root)?;
            for n in ["images", "sparse", "dense", "dense/images", "dense/sparse"] {
                fs::create_dir(root.join(n))?;
            }
            let mut bytes = 0u64;
            for rel in &files {
                let remaining = gpu.max_input_bytes.checked_sub(bytes).ok_or(Error::Limit)?;
                bytes += copy_model(&flight.root.join(rel), &root.join(rel), remaining, cancel)?;
                if digest(&root.join(rel), gpu.max_input_bytes, cancel)? != hashes[rel] {
                    return Err(Error::Invalid);
                }
            }
            roots.push(root);
        }
        let abort = AtomicBool::new(false);
        let results = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for ((cluster, gpu), root) in batch.iter().zip(gpus).zip(&roots) {
                let abort = &abort;
                let c = colmap::Config {
                    image_count: flight.registered as u32,
                    max_image_side: flight.plan.sparse.max_image_side,
                    threads: gpu.threads,
                    device: super::Device::Cuda,
                    gpu_index: Some(0),
                    pairing: flight.plan.sparse.pairing,
                };
                handles.push(scope.spawn(move || {
                    let result = super::cuda_candidate::run_prepared_cluster(
                        root,
                        &c,
                        partition.max_sources,
                        cache_gib,
                        gpu,
                        ordered_names,
                        cluster,
                        || cancel.load(Ordering::Acquire) || abort.load(Ordering::Acquire),
                    )
                    .map_err(dense_error);
                    if result.is_err() {
                        abort.store(true, Ordering::Release);
                    }
                    result
                }));
            }
            let mut error = None;
            let mut cancelled = false;
            for h in handles {
                match h.join() {
                    Ok(Ok(_)) => {}
                    Ok(Err(Error::Cancelled)) => cancelled = true,
                    Ok(Err(e)) => {
                        abort.store(true, Ordering::Release);
                        if error.is_none() {
                            error = Some(e);
                        }
                    }
                    Err(_) => {
                        abort.store(true, Ordering::Release);
                        error = Some(Error::WorkerPanic);
                    }
                }
            }
            // Sibling cancellation can finish before the worker that caused it.
            match error {
                Some(e) => Err(e),
                None if cancelled => Err(Error::Cancelled),
                None => Ok(()),
            }
        });
        results?;
        for ((cluster, gpu), root) in batch.iter().zip(gpus).zip(roots) {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            for rel in &files {
                if digest(&root.join(rel), gpu.max_input_bytes, cancel)? != hashes[rel] {
                    return Err(Error::Invalid);
                }
            }
            let path = root.join("dense/fused.ply");
            let bytes = fs::symlink_metadata(&path)?.len();
            let sha = digest(&path, gpu.cloud.max_bytes, cancel)?;
            inputs.push(super::cloud_fusion::Input {
                cluster: cluster.id,
                frame_sha256: aligned.model_sha256.clone(),
                sha256: sha,
                bytes,
                path,
            });
            progress(Stage::Dense, inputs.len() as u64, total);
        }
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    let ids: Vec<_> = clusters.iter().map(|c| c.id).collect();
    super::cloud_fusion::fuse(
        &inputs,
        &ids,
        &aligned.model_sha256,
        &work.join("fusion-scratch"),
        cloud_out,
        fusion,
        || cancel.load(Ordering::Acquire),
    )
    .map_err(Error::Fusion)
}

/// Trusted host TSDF route using geometric depth receipts from a qualified
/// dense worker. The caller supplies a complete or explicitly selected view
/// inventory; no implicit acceptance of missing views. Bounding box is metric.
pub fn reconstruct_tsdf(
    flight: &PreparedFlight,
    aligned: &QualifiedAlignment,
    depth_root: &Path,
    receipts: &BTreeMap<String, (String, u64)>,
    output: &Path,
    origin: [f64; 3],
    spacing: f64,
    bounds: ([f64; 3], [f64; 3]),
    p: super::tsdf_blocks::Policy,
    cancel: &AtomicBool,
) -> Result<super::tsdf_blocks::Receipt, Error> {
    if aligned.model_sha256 != flight.model_sha256
        || !output.is_absolute()
        || output.exists()
        || output.starts_with(&flight.root)
        || output.starts_with(depth_root)
        || receipts.len() < usize::from(p.volume.min_views)
        || receipts.len() > p.max_views
        || p.max_work_bytes > flight.plan.admission.budget.host_bytes
        || p.max_output_bytes > flight.plan.admission.budget.scratch_bytes
    {
        return Err(Error::Invalid);
    }
    if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256 {
        return Err(Error::Invalid);
    }
    let mut inputs = Vec::with_capacity(receipts.len());
    for v in &flight.model.views {
        if let Some((sha, bytes)) = receipts.get(&v.name) {
            inputs.push(super::tsdf_source::DepthInput {
                view: v.clone(),
                sha256: sha.clone(),
                bytes: *bytes,
            });
        }
    }
    if inputs.len() != receipts.len() {
        return Err(Error::Invalid);
    }
    let mut source = super::tsdf_source::Source::open(
        depth_root,
        &aligned.model_sha256,
        &inputs,
        aligned.alignment,
        flight.plan.admission.budget.scratch_bytes,
        cancel,
    )
    .map_err(Error::Tsdf)?;
    let ids = super::tsdf_source::blocks_for_bounds(
        origin,
        spacing,
        p.block_cells,
        bounds.0,
        bounds.1,
        p.max_blocks,
    )
    .map_err(Error::Tsdf)?;
    let identity = source.identity.clone();
    // Private staging so the public package is never published before final
    // model identity verification. Rename is within the same filesystem.
    let parent = output.parent().ok_or(Error::Invalid)?;
    let staging = parent.join(format!(".tsdf-flight-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let q = super::tsdf_blocks::build(
            &mut source,
            &identity,
            &ids,
            &staging,
            origin,
            spacing,
            aligned.epsg,
            p,
            || cancel.load(Ordering::Acquire),
        )
        .map_err(Error::Tsdf)?;
        if model_digest(&flight.root, &flight.model.views, cancel)? != aligned.model_sha256
            || output.exists()
        {
            return Err(Error::Invalid);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        fs::rename(&staging, output)?;
        Ok(q)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_selection_fails_on_multiple_components() {
        let p = std::env::temp_dir().join(format!("ovg-flight-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(p.join("sparse")).unwrap();
        assert!(matches!(model_index(&p), Err(Error::Registration)));
        for i in 0..2 {
            let d = p.join("sparse").join(i.to_string());
            fs::create_dir(&d).unwrap();
            for n in ["cameras.bin", "images.bin", "points3D.bin"] {
                fs::write(d.join(n), [1]).unwrap();
            }
            if i == 0 {
                assert_eq!(model_index(&p).unwrap(), 0);
            }
        }
        assert!(matches!(model_index(&p), Err(Error::AmbiguousModel)));
        let _ = fs::remove_dir_all(p);
    }
    #[test]
    fn text_views_digest_binds_the_parsed_cameras() {
        let p = std::env::temp_dir().join(format!("ovg-text-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("cameras.txt"), "1 PINHOLE 100 80 50 51 49 39\n").unwrap();
        fs::write(p.join("images.txt"), "1 1 0 0 0 1 2 3 1 a.jpg\n\n").unwrap();
        let (v, a) = text_views(&p, 10).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(text_views(&p, 10).unwrap().1, a);
        // A moved camera changes the digest the products check against.
        fs::write(p.join("images.txt"), "1 1 0 0 0 1 2 4 1 a.jpg\n\n").unwrap();
        assert_ne!(text_views(&p, 10).unwrap().1, a);
        let _ = fs::remove_dir_all(p);
    }
}
