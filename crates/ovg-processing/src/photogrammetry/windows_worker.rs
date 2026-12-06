//! Experimental Windows CPU sparse worker with suspended launch and Job Object.
//! Job Objects provide resource/lifetime containment, NOT filesystem/network isolation.
//! Only trusted host qualification/testing may invoke this path; no Desktop IPC.
use super::{
    colmap,
    local_worker::{self, ApprovedPack, Limits},
    Device,
};
use std::{
    ffi::{OsStr, OsString},
    path::{Component, Path},
};
#[derive(Debug)]
pub enum Error {
    Unsupported,
    Invalid,
    Limit,
    Cancelled,
    SourceChanged,
    SourceBusy,
    NoCopyUnsupported,
    Timeout,
    Failed(u32),
    Io(std::io::Error),
    Pack(local_worker::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
/// Windows CRT-compatible quoting. No command interpreter is invoked.
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
fn quote(arg: &[u16]) -> Result<Vec<u16>, Error> {
    if arg.contains(&0) {
        return Err(Error::Invalid);
    }
    let mut out = vec![34];
    let mut slash = 0usize;
    for &ch in arg {
        if ch == 92 {
            slash += 1;
            continue;
        }
        let n = if ch == 34 { slash * 2 + 1 } else { slash };
        out.extend(std::iter::repeat_n(92, n));
        slash = 0;
        out.push(ch);
    }
    out.extend(std::iter::repeat_n(92, slash * 2));
    out.push(34);
    Ok(out)
}
/// The shared planner uses a stable `/work` root so Linux containers and Windows
/// workers consume the same plan. Translate only that reserved root to the
/// canonical staging directory before creating a Windows process.
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
fn localize_work_path(root: &Path, arg: &OsStr) -> Result<OsString, Error> {
    let Some(value) = arg.to_str() else {
        return Ok(arg.to_owned());
    };
    let relative = if value == "/work" {
        Some("")
    } else {
        value.strip_prefix("/work/")
    };
    let Some(relative) = relative else {
        return Ok(arg.to_owned());
    };
    let path = Path::new(relative);
    if path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(Error::Invalid);
    }
    if relative.is_empty() {
        return Ok(root.as_os_str().to_owned());
    }
    Ok(root.join(path).into_os_string())
}
/// CPU-only, fixed internal commands. No untrusted command strings or executable paths.
/// Caller must ensure a dedicated trusted test account, immutable pack and input,
/// offline ACL/firewall containment, disk quota and independent output validation.
pub fn sparse_candidate(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    max_processes: u32,
    cancelled: impl FnMut() -> bool,
) -> Result<(), Error> {
    sparse_candidate_profile(
        root,
        pack,
        config,
        limits,
        approved_manifest,
        max_processes,
        None,
        cancelled,
        |_, _| {},
    )
}
/// A verified read-only view lives outside the writable job root. The host
/// keeps the source read leases and sandbox alive across all processing steps.
#[cfg(windows)]
pub(super) struct DirectInput<'a> {
    pub images: &'a Path,
    pub scratch_cap: u64,
    pub view: &'a super::windows_input_view::ReadOnlyView,
    pub sandbox: &'a super::windows_sandbox::Container,
}
#[cfg(not(windows))]
pub(super) type DirectInput<'a> = &'a ();
pub fn sparse_candidate_profile(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    max_processes: u32,
    profile: Option<&colmap::QualityProfile>,
    cancelled: impl FnMut() -> bool,
    progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    sparse_candidate_profile_inner(
        root,
        pack,
        config,
        limits,
        approved_manifest,
        max_processes,
        profile,
        None,
        cancelled,
        progress,
    )
}
pub(super) fn sparse_candidate_profile_inner(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    max_processes: u32,
    profile: Option<&colmap::QualityProfile>,
    direct: Option<&DirectInput<'_>>,
    mut cancelled: impl FnMut() -> bool,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), Error> {
    if config.device != Device::Cpu || config.gpu_index.is_some() {
        return Err(Error::Unsupported);
    }
    if !root.is_absolute()
        || !local_worker::valid_limits(limits)
        || max_processes == 0
        || max_processes > 32
    {
        return Err(Error::Invalid);
    }
    #[cfg(not(windows))]
    {
        let _ = (
            pack,
            approved_manifest,
            profile,
            direct,
            &mut cancelled,
            &mut progress,
        );
        Err(Error::Unsupported)
    }
    #[cfg(windows)]
    {
        use std::{fs, time::Instant};
        let binary = local_worker::verify(pack).map_err(Error::Pack)?;
        let root = root.canonicalize()?;
        if binary.starts_with(&root) || root.parent().is_none() || root.join("database.db").exists()
        {
            return Err(Error::Invalid);
        }
        plain_path(&root, &root.join("sparse"), true)?;
        if fs::read_dir(root.join("sparse"))?.next().is_some() {
            return Err(Error::Invalid);
        }
        let layout = if let Some(input) = direct {
            input.view.check()?;
            colmap::Layout::with_input_root(root.clone(), input.images.to_path_buf())
                .map_err(|_| Error::Invalid)?
        } else {
            check_input(
                &root,
                config.image_count,
                limits.input_bytes,
                approved_manifest,
                &mut cancelled,
            )?;
            colmap::Layout::from_host_root(root.clone()).map_err(|_| Error::Invalid)?
        };
        // The preselection list is generated only from verified, normalized image names.
        // Keep the same geometric verification as the normal COLMAP matcher.
        let preselected = if let Some(p) = profile {
            use std::io::{Read, Write};
            let mut gps = Vec::with_capacity(config.image_count as usize);
            for i in 1..=config.image_count {
                if cancelled() {
                    return Err(Error::Cancelled);
                }
                let path = layout.images().join(format!("image_{i:06}.jpg"));
                let mut data = Vec::new();
                fs::File::open(path)?.take(1 << 20).read_to_end(&mut data)?;
                gps.push(
                    super::exif::jpeg(&data, 1 << 20)
                        .ok()
                        .flatten()
                        .and_then(|m| m.gps)
                        .map(|g| (g.latitude, g.longitude)),
                );
            }
            let ordered = matches!(config.pairing, colmap::Pairing::Sequential { .. });
            if let Some(pairs) =
                colmap::candidate_pairs(&gps, ordered, p).map_err(|_| Error::Invalid)?
            {
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(root.join("match-pairs.txt"))?;
                for (i, j) in pairs {
                    writeln!(f, "image_{:06}.jpg image_{:06}.jpg", i + 1, j + 1)?;
                }
                f.sync_all()?;
                true
            } else {
                false
            }
        } else {
            false
        };
        let plan = colmap::sparse_plan_profile(&layout, config, profile, preselected)
            .map_err(|_| Error::Invalid)?;
        let start = Instant::now();
        let total = plan.len() as u64;
        for (index, s) in plan.into_iter().enumerate() {
            progress(index as u64, total);
            let remaining = limits
                .timeout
                .checked_sub(start.elapsed())
                .ok_or(Error::Timeout)?;
            if remaining.is_zero() {
                return Err(Error::Timeout);
            }
            run_step(
                &root,
                &binary,
                &s,
                limits.address_space_bytes,
                max_processes,
                remaining,
                direct.map_or(
                    limits
                        .input_bytes
                        .saturating_add(profile.map_or(1 << 30, |p| p.scratch_extra)),
                    |d| d.scratch_cap,
                ),
                direct.map(|d| d.sandbox),
                &mut cancelled,
            )?;
        }
        if let Some(input) = direct {
            input.view.check()?;
        }
        progress(total, total);
        let found = fs::read_dir(root.join("sparse"))?
            .filter_map(Result::ok)
            .any(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && ["cameras.bin", "images.bin", "points3D.bin"]
                        .iter()
                        .all(|n| {
                            fs::symlink_metadata(e.path().join(n)).is_ok_and(|m| {
                                m.file_type().is_file()
                                    && m.len() > 0
                                    && m.len() <= limits.max_file_bytes
                            })
                        })
            });
        if !found {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

/// A host-only Windows preparation result. It is an unaligned reconstruction,
/// not a georeferenced product or a Desktop capability.
#[derive(Debug)]
pub struct PreparedCandidate {
    pub model: local_worker::Prepared,
    pub input_sha256: String,
    pub sparse_sha256: String,
    pub model_sha256: String,
    pub registered: usize,
}

#[cfg(windows)]
pub(super) fn plain_path(
    root: &Path,
    path: &Path,
    directory: bool,
) -> Result<std::fs::Metadata, Error> {
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_attributes() & 0x400 != 0
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file()
        }
        || !path.canonicalize()?.starts_with(root)
    {
        return Err(Error::Invalid);
    }
    Ok(meta)
}

#[cfg(windows)]
pub(super) fn check_input(
    root: &Path,
    count: u32,
    bytes: u64,
    expected: &str,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    plain_path(root, &root.join("images"), true)?;
    plain_path(root, &root.join("input-manifest.json"), false)?;
    let mut found = 0u32;
    for entry in std::fs::read_dir(root.join("images"))? {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let entry = entry?;
        plain_path(root, &entry.path(), false)?;
        found = found.checked_add(1).ok_or(Error::Limit)?;
        if found > count {
            return Err(Error::Invalid);
        }
    }
    if found != count {
        return Err(Error::Invalid);
    }
    let hash = super::ingest::verify_staged(root, count, bytes, &mut *cancelled).map_err(|_| {
        if cancelled() {
            Error::Cancelled
        } else {
            Error::Invalid
        }
    })?;
    if hash != expected {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// Fingerprint the exact selected private sparse model, including optional
/// COLMAP 4.x rigs/frames and metadata files. No arbitrary directory traversal.
pub fn sparse_model_fingerprint(
    root: &Path,
    model_index: u32,
    max_bytes: u64,
    mut cancelled: impl FnMut() -> bool,
) -> Result<String, Error> {
    if !root.is_absolute() || max_bytes == 0 {
        return Err(Error::Invalid);
    }
    #[cfg(not(windows))]
    {
        let _ = (model_index, &mut cancelled);
        Err(Error::Unsupported)
    }
    #[cfg(windows)]
    {
        use sha2::{Digest, Sha256};
        use std::{fs, io::Read};
        let root = root.canonicalize()?;
        let sparse = root.join("sparse");
        plain_path(&root, &sparse, true)?;
        let model = sparse.join(model_index.to_string());
        plain_path(&root, &model, true)?;
        // Ambiguous components are not silently accepted.
        let mut entries = fs::read_dir(&sparse)?;
        if entries
            .next()
            .transpose()?
            .is_none_or(|e| e.path() != model)
            || entries.next().is_some()
        {
            return Err(Error::Invalid);
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&model)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| Error::Invalid)?;
            if !matches!(
                name.as_str(),
                "cameras.bin"
                    | "images.bin"
                    | "points3D.bin"
                    | "rigs.bin"
                    | "frames.bin"
                    | "project.ini"
            ) {
                return Err(Error::Invalid);
            }
            names.push(name);
        }
        for required in ["cameras.bin", "images.bin", "points3D.bin"] {
            if !names.iter().any(|n| n == required) {
                return Err(Error::Invalid);
            }
        }
        names.sort();
        let mut hash = Sha256::new();
        hash.update(b"ovg-windows-sparse-v1\0");
        let mut total = 0u64;
        for name in names {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let path = model.join(&name);
            let meta = plain_path(&root, &path, false)?;
            if meta.len() == 0 || meta.len() > max_bytes {
                return Err(Error::Limit);
            }
            total = total.checked_add(meta.len()).ok_or(Error::Limit)?;
            if total > max_bytes {
                return Err(Error::Limit);
            }
            hash.update((name.len() as u32).to_le_bytes());
            hash.update(name.as_bytes());
            hash.update(meta.len().to_le_bytes());
            let mut file = fs::File::open(path)?;
            let mut buffer = [0; 65536];
            let mut read = 0u64;
            loop {
                if cancelled() {
                    return Err(Error::Cancelled);
                }
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                read += n as u64;
                if read > meta.len() {
                    return Err(Error::Invalid);
                }
                hash.update(&buffer[..n]);
            }
            if read != meta.len() {
                return Err(Error::Invalid);
            }
        }
        Ok(format!("{:x}", hash.finalize()))
    }
}

#[cfg(windows)]
pub(super) fn validate_prepared_output(
    root: &Path,
    count: u32,
    limits: Limits,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<local_worker::Prepared, Error> {
    use super::{colmap_model, images};
    use std::{fs, io::Read};
    for name in ["dense", "dense/images", "dense/sparse", "model-text"] {
        plain_path(root, &root.join(name), true)?;
    }
    let read_text = |name: &str, cap: u64| -> Result<String, Error> {
        let path = root.join("model-text").join(name);
        let meta = plain_path(root, &path, false)?;
        let cap = cap.min(limits.max_file_bytes);
        if meta.len() == 0 || meta.len() > cap {
            return Err(Error::Limit);
        }
        let mut text = String::new();
        fs::File::open(path)?
            .take(cap + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 != meta.len() {
            return Err(Error::Invalid);
        }
        Ok(text)
    };
    let cameras = read_text("cameras.txt", 16 << 20)?;
    let image_text = read_text("images.txt", 128 << 20)?;
    let views =
        colmap_model::parse(&cameras, &image_text, count as usize).map_err(|_| Error::Invalid)?;
    if views.len() < 2 || views.len() * 100 < count as usize * 95 {
        return Err(Error::Invalid);
    }
    for name in ["cameras.bin", "images.bin", "points3D.bin"] {
        let m = plain_path(root, &root.join("dense/sparse").join(name), false)?;
        if m.len() == 0 || m.len() > limits.max_file_bytes {
            return Err(Error::Limit);
        }
    }
    let points = plain_path(root, &root.join("model-text/points3D.txt"), false)?;
    if points.len() == 0 || points.len() > limits.max_file_bytes.min(256 << 20) {
        return Err(Error::Limit);
    }
    let image_dir = root.join("dense/images");
    let mut bytes = 0u64;
    let mut expected = std::collections::BTreeSet::new();
    for view in &views {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let index = view
            .name
            .strip_prefix("image_")
            .and_then(|s| s.strip_suffix(".jpg"))
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or(Error::Invalid)?;
        if index == 0
            || index > count
            || view.name != format!("image_{index:06}.jpg")
            || !expected.insert(view.name.clone())
        {
            return Err(Error::Invalid);
        }
        let path = image_dir.join(&view.name);
        let meta = plain_path(root, &path, false)?;
        if meta.len() == 0 || meta.len() > limits.max_file_bytes.min(128 << 20) {
            return Err(Error::Limit);
        }
        bytes = bytes.checked_add(meta.len()).ok_or(Error::Limit)?;
        if bytes > 8 * 1024 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let header = images::Limits {
            max_header_bytes: 1 << 20,
            max_side: 16384,
            max_pixels: 80_000_000,
        };
        let mut data = Vec::new();
        fs::File::open(path)?
            .take(header.max_header_bytes as u64)
            .read_to_end(&mut data)?;
        let dimensions = images::jpeg_dimensions(&data, header).map_err(|_| Error::Invalid)?;
        if dimensions.width != view.width || dimensions.height != view.height {
            return Err(Error::Invalid);
        }
    }
    for entry in fs::read_dir(&image_dir)? {
        let entry = entry?;
        plain_path(root, &entry.path(), false)?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Invalid)?;
        if !expected.remove(&name) {
            return Err(Error::Invalid);
        }
    }
    if !expected.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(local_worker::Prepared {
        images: image_dir,
        views,
    })
}

/// Run COLMAP's CPU-compatible undistorter and model converter on a previously
/// verified sparse model. Caller supplies approved input and sparse digests.
/// Use only a trusted, isolated test root with independently enforced ACL,
/// disk quota and network containment. Job Objects do not provide those gates.
pub fn prepare_ortho_candidate(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    model_index: u32,
    approved_sparse: &str,
    max_processes: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PreparedCandidate, Error> {
    prepare_ortho_candidate_profile(
        root,
        pack,
        config,
        limits,
        approved_manifest,
        model_index,
        approved_sparse,
        max_processes,
        None,
        cancel,
    )
}
pub fn prepare_ortho_candidate_profile(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    model_index: u32,
    approved_sparse: &str,
    max_processes: u32,
    profile: Option<&colmap::QualityProfile>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PreparedCandidate, Error> {
    prepare_ortho_candidate_inner(
        root,
        pack,
        config,
        limits,
        approved_manifest,
        model_index,
        approved_sparse,
        max_processes,
        profile,
        None,
        cancel,
    )
}
pub(super) fn prepare_ortho_candidate_inner(
    root: &Path,
    pack: &ApprovedPack,
    config: &colmap::Config,
    limits: Limits,
    approved_manifest: &str,
    model_index: u32,
    approved_sparse: &str,
    max_processes: u32,
    profile: Option<&colmap::QualityProfile>,
    direct: Option<&DirectInput<'_>>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PreparedCandidate, Error> {
    use std::sync::atomic::Ordering;
    if config.device != Device::Cpu || config.gpu_index.is_some() {
        return Err(Error::Unsupported);
    }
    if !root.is_absolute()
        || !local_worker::valid_limits(limits)
        || !(2..=4096).contains(&config.image_count)
        || !(1..=32).contains(&max_processes)
        || !super::digest(approved_manifest)
        || !super::digest(approved_sparse)
    {
        return Err(Error::Invalid);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    #[cfg(not(windows))]
    {
        let _ = (pack, model_index, profile, direct);
        Err(Error::Unsupported)
    }
    #[cfg(windows)]
    {
        use std::{fs, time::Instant};
        let started = Instant::now();
        let mut cancelled = || cancel.load(Ordering::Acquire);
        let root = root.canonicalize()?;
        if root.parent().is_none() {
            return Err(Error::Invalid);
        }
        let binary = local_worker::verify(pack).map_err(Error::Pack)?;
        if binary.starts_with(&root) {
            return Err(Error::Invalid);
        }
        for name in ["dense", "model-text"] {
            match fs::symlink_metadata(root.join(name)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(Error::Invalid),
            }
        }
        if let Some(input) = direct {
            input.view.check()?;
        } else {
            check_input(
                &root,
                config.image_count,
                limits.input_bytes,
                approved_manifest,
                &mut cancelled,
            )?;
        }
        if sparse_model_fingerprint(&root, model_index, limits.max_file_bytes, &mut cancelled)?
            != approved_sparse
        {
            return Err(Error::Invalid);
        }
        let layout = if let Some(input) = direct {
            colmap::Layout::with_input_root(root.clone(), input.images.to_path_buf())
                .map_err(|_| Error::Invalid)?
        } else {
            colmap::Layout::from_host_root(root.clone()).map_err(|_| Error::Invalid)?
        };
        let plan =
            colmap::ortho_prepare_plan(&layout, config, model_index).map_err(|_| Error::Invalid)?;
        fs::create_dir(root.join("dense"))?;
        fs::create_dir(root.join("model-text"))?;
        for step in plan {
            let remaining = limits
                .timeout
                .checked_sub(started.elapsed())
                .filter(|d| !d.is_zero())
                .ok_or(Error::Timeout)?;
            run_step(
                &root,
                &binary,
                &step,
                limits.address_space_bytes,
                max_processes,
                remaining,
                direct.map_or(
                    limits
                        .input_bytes
                        .saturating_add(profile.map_or(1 << 30, |p| p.scratch_extra)),
                    |d| d.scratch_cap,
                ),
                direct.map(|d| d.sandbox),
                &mut cancelled,
            )?;
        }
        let model = validate_prepared_output(&root, config.image_count, limits, &mut cancelled)?;
        if let Some(input) = direct {
            input.view.check()?;
        } else {
            check_input(
                &root,
                config.image_count,
                limits.input_bytes,
                approved_manifest,
                &mut cancelled,
            )?;
        }
        if sparse_model_fingerprint(&root, model_index, limits.max_file_bytes, &mut cancelled)?
            != approved_sparse
        {
            return Err(Error::Invalid);
        }
        // Use the existing model receipt format, so the GCP reader can reopen it.
        let model_sha256 =
            super::flight::model_digest(&root, &model.views, cancel).map_err(|_| {
                if cancelled() {
                    Error::Cancelled
                } else {
                    Error::Invalid
                }
            })?;
        if cancelled() {
            return Err(Error::Cancelled);
        }
        if started.elapsed() >= limits.timeout {
            return Err(Error::Timeout);
        }
        let registered = model.views.len();
        super::flight::reopen_model(&root, &model_sha256, registered, cancel).map_err(|_| {
            if cancelled() {
                Error::Cancelled
            } else {
                Error::Invalid
            }
        })?;
        if cancelled() {
            return Err(Error::Cancelled);
        }
        if started.elapsed() >= limits.timeout {
            return Err(Error::Timeout);
        }
        Ok(PreparedCandidate {
            model,
            input_sha256: approved_manifest.into(),
            sparse_sha256: approved_sparse.into(),
            model_sha256,
            registered,
        })
    }
}

pub(super) fn valid_gpu_uuid(value: &str) -> bool {
    value.strip_prefix("GPU-").is_some_and(|s| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    })
}

#[cfg(windows)]
fn run_step(
    root: &Path,
    binary: &Path,
    step: &colmap::Step,
    memory: u64,
    max_processes: u32,
    timeout: std::time::Duration,
    scratch_cap: u64,
    sandbox: Option<&super::windows_sandbox::Container>,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    run_step_inner(
        root,
        binary,
        &step.args,
        memory,
        max_processes,
        timeout,
        None,
        None,
        None,
        Some(scratch_cap),
        sandbox,
        cancelled,
    )
}

/// Only a trusted host may call this candidate. CUDA_VISIBLE_DEVICES is a
/// selection hint, not a security boundary; host isolation remains mandatory.
#[cfg(windows)]
pub(super) fn run_cuda_step(
    root: &Path,
    binary: &Path,
    step: &colmap::Step,
    memory: u64,
    max_processes: u32,
    timeout: std::time::Duration,
    gpu_uuid: &str,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    if !valid_gpu_uuid(gpu_uuid)
        || !matches!(step.stage, colmap::Stage::Depth | colmap::Stage::Fuse)
    {
        return Err(Error::Invalid);
    }
    run_step_inner(
        root,
        binary,
        &step.args,
        memory,
        max_processes,
        timeout,
        Some(gpu_uuid),
        None,
        None,
        None,
        None,
        cancelled,
    )
}

#[cfg(windows)]
fn pdal_gdal_data(runtime: &Path) -> Result<std::path::PathBuf, Error> {
    let base = runtime.join("share/gdal");
    if base.exists() {
        plain_path(runtime, &base, true)?;
        return Ok(base);
    }
    // QGIS standalone/OSGeo installation layout.
    for dir in [
        "apps",
        "apps/gdal",
        "apps/gdal/share",
        "apps/gdal/share/gdal",
    ] {
        plain_path(runtime, &runtime.join(dir), true)?;
    }
    Ok(runtime.join("apps/gdal/share/gdal"))
}

/// Trusted, fixed PDAL pipelines only. External provider dependency/ACL and
/// network/disk qualification remains a host responsibility.
#[cfg(windows)]
pub(super) fn run_pdal_pipeline(
    root: &Path,
    binary: &Path,
    runtime: &Path,
    decode: bool,
    limits: Limits,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    let runtime = runtime.canonicalize()?;
    plain_path(&runtime, &runtime, true)?;
    let bin = runtime.join("bin");
    plain_path(&runtime, &bin, true)?;
    if binary != bin.join("pdal.exe").canonicalize()? {
        return Err(Error::Invalid);
    }
    for name in ["share", "share/proj"] {
        plain_path(&runtime, &runtime.join(name), true)?;
    }
    pdal_gdal_data(&runtime)?;
    plain_path(&runtime, &runtime.join("share/proj/proj.db"), false)?;
    let name = if decode {
        "decode.json"
    } else {
        "compress.json"
    };
    plain_path(root, &root.join(name), false)?;
    let args = [OsString::from("pipeline"), OsString::from(name)];
    run_step_inner(
        root,
        binary,
        &args,
        limits.address_space_bytes,
        16,
        limits.timeout,
        None,
        Some(&runtime),
        None,
        None,
        None,
        cancelled,
    )
}
/// Fixed raster operations on a host-owned private stage. No user CLI arguments.
#[cfg(windows)]
pub(super) enum RasterAction {
    Convert {
        tiled: bool,
        elevation: bool,
        block: u16,
        threads: u8,
    },
    Info,
    Validate,
    Decode {
        elevation: bool,
    },
    Window {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        elevation: bool,
    },
}
#[cfg(windows)]
pub(super) fn run_gdal(
    root: &Path,
    binary: &Path,
    runtime: &Path,
    action: RasterAction,
    limits: Limits,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    let runtime = runtime.canonicalize()?;
    plain_path(&runtime, &runtime, true)?;
    plain_path(&runtime, &runtime.join("bin"), true)?;
    plain_path(&runtime, &runtime.join("share"), true)?;
    plain_path(&runtime, &runtime.join("share/proj"), true)?;
    plain_path(&runtime, &runtime.join("share/proj/proj.db"), false)?;
    pdal_gdal_data(&runtime)?;
    let (exe, args, capture): (&str, Vec<OsString>, Option<&str>) = match action {
        RasterAction::Convert {
            tiled,
            elevation,
            block,
            threads,
        } => {
            if !matches!(block, 256 | 512 | 1024)
                || !(1..=16).contains(&threads)
                || tiled && elevation
            {
                return Err(Error::Invalid);
            }
            let input = if tiled { "mosaic.vrt" } else { "input.tif" };
            plain_path(root, &root.join(input), false)?;
            let mut a =
                super::mosaic_export::cog_args(block, threads).map_err(|_| Error::Invalid)?;
            a.truncate(a.len() - 2);
            a.extend([
                "-co".into(),
                "OVERVIEWS=IGNORE_EXISTING".into(),
                "-co".into(),
                "PREDICTOR=NO".into(),
                "-co".into(),
                "INTERLEAVE=PIXEL".into(),
                "-q".into(),
                "-strict".into(),
                input.into(),
                "output.cog.tif".into(),
            ]);
            ("gdal_translate.exe", a, None)
        }
        RasterAction::Info => (
            "gdalinfo.exe",
            vec![
                "-json".into(),
                "-nofl".into(),
                "-noct".into(),
                "-norat".into(),
                "output.cog.tif".into(),
            ],
            Some("info.json"),
        ),
        RasterAction::Validate => (
            "gdal.exe",
            vec![
                "driver".into(),
                "cog".into(),
                "validate".into(),
                "--full-check".into(),
                "yes".into(),
                "output.cog.tif".into(),
            ],
            Some("validate.log"),
        ),
        RasterAction::Decode { elevation } => (
            "gdal_translate.exe",
            vec![
                "-q".into(),
                "-strict".into(),
                "-of".into(),
                "ENVI".into(),
                "-co".into(),
                "INTERLEAVE=BIP".into(),
                "-co".into(),
                "SUFFIX=ADD".into(),
                "-ot".into(),
                if elevation {
                    "Float32".into()
                } else {
                    "Byte".into()
                },
                "output.cog.tif".into(),
                "decoded.raw".into(),
            ],
            None,
        ),
        RasterAction::Window {
            x,
            y,
            width,
            height,
            elevation,
        } => {
            if width == 0
                || height == 0
                || width > 1024
                || height > 1024
                || x.checked_add(width).is_none()
                || y.checked_add(height).is_none()
            {
                return Err(Error::Invalid);
            }
            (
                "gdal_translate.exe",
                vec![
                    "-q".into(),
                    "-strict".into(),
                    "-of".into(),
                    "ENVI".into(),
                    "-co".into(),
                    "INTERLEAVE=BIP".into(),
                    "-co".into(),
                    "SUFFIX=ADD".into(),
                    "-ot".into(),
                    if elevation {
                        "Float32".into()
                    } else {
                        "Byte".into()
                    },
                    "-srcwin".into(),
                    x.to_string().into(),
                    y.to_string().into(),
                    width.to_string().into(),
                    height.to_string().into(),
                    "output.cog.tif".into(),
                    "window.raw".into(),
                ],
                None,
            )
        }
    };
    if binary != runtime.join("bin").join(exe).canonicalize()? {
        return Err(Error::Invalid);
    }
    if !matches!(action, RasterAction::Convert { .. }) {
        plain_path(root, &root.join("output.cog.tif"), false)?;
    }
    let capture = capture.map(|name| root.join(name));
    run_step_inner(
        root,
        binary,
        &args,
        limits.address_space_bytes,
        16,
        limits.timeout,
        None,
        Some(&runtime),
        capture.as_deref(),
        None,
        None,
        cancelled,
    )
}

#[cfg(windows)]
fn run_step_inner(
    root: &Path,
    binary: &Path,
    args: &[OsString],
    memory: u64,
    max_processes: u32,
    timeout: std::time::Duration,
    gpu_uuid: Option<&str>,
    pdal_runtime: Option<&Path>,
    capture: Option<&Path>,
    cpu_scratch_cap: Option<u64>,
    existing_sandbox: Option<&super::windows_sandbox::Container>,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    use std::{
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
        ptr::{null, null_mut},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess,
                GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread,
                TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW,
                CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
            },
        },
    };
    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }
    fn err() -> Error {
        Error::Io(std::io::Error::last_os_error())
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let mem = usize::try_from(memory).map_err(|_| Error::Limit)?;
    let mut command = quote(&binary.as_os_str().encode_wide().collect::<Vec<_>>())?;
    for a in args {
        command.push(32);
        let a = localize_work_path(root, a)?;
        command.extend(quote(&a.encode_wide().collect::<Vec<_>>())?);
    }
    if command.len() > 32766 {
        return Err(Error::Limit);
    }
    command.push(0);
    let wide = |p: &Path| -> Result<Vec<u16>, Error> {
        let mut v: Vec<_> = p.as_os_str().encode_wide().collect();
        if v.contains(&0) {
            return Err(Error::Invalid);
        }
        v.push(0);
        Ok(v)
    };
    let executable = wide(binary)?;
    let cwd = wide(root)?;
    // Minimal explicit environment. Host must separately qualify DLL resolution.
    let system = std::env::var_os("SystemRoot").ok_or(Error::Invalid)?;
    let system_path = std::path::PathBuf::from(&system);
    if !system_path.is_absolute() {
        return Err(Error::Invalid);
    }
    let temp = root.join("worker-temp");
    std::fs::create_dir_all(&temp)?;
    plain_path(root, &temp, true)?;
    let owned_isolation = if let Some(cap) = cpu_scratch_cap {
        super::windows_sandbox::check_scratch(root, cap)?;
        if existing_sandbox.is_none() {
            Some(super::windows_sandbox::Container::new(root, binary)?)
        } else {
            None
        }
    } else {
        None
    };
    let isolation = existing_sandbox.or(owned_isolation.as_ref());
    let mut env = Vec::<u16>::new();
    let mut variables = Vec::new();
    if let Some(gpu) = gpu_uuid {
        variables.push(("CUDA_VISIBLE_DEVICES", OsString::from(gpu)));
    }
    if let Some(runtime) = pdal_runtime {
        // Do not inherit developer shell, plugin, network or unrelated PATH settings.
        let mut paths = vec![runtime.join("bin")];
        if binary.file_name() == Some(OsStr::new("gdal.exe")) {
            // Installed QGIS's full COG validator uses its bundled Python.
            // Explicit trusted runtime only; no user-site packages or inherited Python paths.
            for dir in [
                "apps",
                "apps/Python312",
                "apps/Python312/Lib",
                "apps/Python312/Lib/encodings",
                "apps/Python312/Lib/site-packages",
                "apps/Python312/Lib/site-packages/osgeo",
            ] {
                plain_path(runtime, &runtime.join(dir), true)?;
            }
            for file in [
                "apps/Python312/Lib/encodings/__init__.py",
                "apps/Python312/Lib/site-packages/osgeo/__init__.py",
            ] {
                plain_path(runtime, &runtime.join(file), false)?;
            }
            let py = runtime.join("apps/Python312");
            paths.push(py.clone());
            variables.extend([
                ("PYTHONHOME", py.as_os_str().to_owned()),
                ("PYTHONPATH", py.join("Lib/site-packages").into_os_string()),
                ("PYTHONNOUSERSITE", OsString::from("1")),
                ("PYTHONDONTWRITEBYTECODE", OsString::from("1")),
            ]);
        }
        paths.push(system_path.join("System32"));
        let path = std::env::join_paths(paths).map_err(|_| Error::Invalid)?;
        variables.extend([
            ("GDAL_DATA", pdal_gdal_data(runtime)?.into_os_string()),
            ("GDAL_DRIVER_PATH", OsString::from("disable")),
            ("GDAL_PAM_ENABLED", OsString::from("NO")),
            ("GDAL_CACHEMAX", OsString::from("128")),
            ("PATH", path),
            ("PROJ_DATA", runtime.join("share/proj").into_os_string()),
            ("PROJ_NETWORK", OsString::from("OFF")),
            // PDAL requires a home directory; keep caches inside this job.
            ("HOME", temp.as_os_str().to_owned()),
            ("USERPROFILE", temp.as_os_str().to_owned()),
            ("APPDATA", temp.as_os_str().to_owned()),
            ("LOCALAPPDATA", temp.as_os_str().to_owned()),
            ("PROJ_USER_WRITABLE_DIRECTORY", temp.as_os_str().to_owned()),
        ]);
    }
    // Windows 10 AppContainer launch needs a complete minimal environment.
    // Do not inherit user credentials, arbitrary PATH or developer settings.
    if cpu_scratch_cap.is_some() {
        let path = std::env::join_paths([
            binary.parent().ok_or(Error::Invalid)?.to_path_buf(),
            system_path.join("System32"),
        ])
        .map_err(|_| Error::Invalid)?;
        variables.extend([
            ("USERPROFILE", temp.as_os_str().to_owned()),
            ("LOCALAPPDATA", temp.as_os_str().to_owned()),
            ("APPDATA", temp.as_os_str().to_owned()),
            ("HOME", temp.as_os_str().to_owned()),
            ("PATH", path),
            (
                "SystemDrive",
                std::env::var_os("SystemDrive").ok_or(Error::Invalid)?,
            ),
        ]);
    }
    variables.extend([
        ("SystemRoot", system),
        ("TEMP", temp.as_os_str().to_owned()),
        ("TMP", temp.as_os_str().to_owned()),
    ]);
    variables.sort_by_key(|(key, _)| key.to_ascii_uppercase());
    for (key, value) in variables {
        env.extend(key.encode_utf16());
        env.push(61);
        let v: Vec<_> = value.encode_wide().collect();
        if v.contains(&0) {
            return Err(Error::Invalid);
        }
        env.extend(v);
        env.push(0);
    }
    env.push(0);
    // SAFETY: valid initialized Win32 structures, owned handles, all UTF-16 buffers
    // stay alive through CreateProcessW; process starts suspended before assignment.
    unsafe {
        let job = Owned(CreateJobObjectW(null(), null()));
        if job.0.is_null() {
            return Err(err());
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_JOB_MEMORY
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        info.BasicLimitInformation.ActiveProcessLimit = max_processes;
        info.JobMemoryLimit = mem;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
        {
            return Err(err());
        }
        let mut startup: STARTUPINFOEXW = std::mem::zeroed();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT;
        let mut inherited = Vec::<Owned>::new();
        let mut handles = Vec::<HANDLE>::new();
        let mut attr_storage = Vec::<usize>::new();
        struct Attr(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for Attr {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        DeleteProcThreadAttributeList(self.0);
                    }
                }
            }
        }
        let mut attribute = Attr(null_mut());
        if let Some(path) = capture {
            // Only the three explicit stdio handles are inheritable by this child.
            // Never inherit arbitrary application handles or invoke a shell.
            let stdout = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            let stderr = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path.with_extension("stderr.log"))?;
            let stdin = std::fs::File::open("NUL")?;
            for file in [&stdin, &stdout, &stderr] {
                let mut handle = null_mut();
                if DuplicateHandle(
                    GetCurrentProcess(),
                    file.as_raw_handle().cast(),
                    GetCurrentProcess(),
                    &mut handle,
                    0,
                    1,
                    DUPLICATE_SAME_ACCESS,
                ) == 0
                {
                    return Err(err());
                }
                inherited.push(Owned(handle));
                handles.push(handle);
            }
            let mut size = 0usize;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            if size == 0 || size > 65536 {
                return Err(err());
            }
            attr_storage.resize(size.div_ceil(std::mem::size_of::<usize>()), 0);
            let list = attr_storage.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0 {
                return Err(err());
            }
            attribute.0 = list;
            if UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                handles.len() * std::mem::size_of::<HANDLE>(),
                null_mut(),
                null(),
            ) == 0
            {
                return Err(err());
            }
            startup.lpAttributeList = list;
            startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = handles[0];
            startup.StartupInfo.hStdOutput = handles[1];
            startup.StartupInfo.hStdError = handles[2];
            flags |= EXTENDED_STARTUPINFO_PRESENT;
        }
        // No unrestricted fallback if sandbox setup or token verification fails.
        let security = isolation.map(|v| v.capabilities());
        if let Some(security) = security.as_ref() {
            if capture.is_some() {
                return Err(Error::Invalid);
            }
            let mut size = 0usize;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            if size == 0 || size > 65536 {
                return Err(err());
            }
            attr_storage.resize(size.div_ceil(std::mem::size_of::<usize>()), 0);
            let list = attr_storage.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0 {
                return Err(err());
            }
            attribute.0 = list;
            if UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                (security as *const _ as *mut core::ffi::c_void).cast(),
                std::mem::size_of_val(security),
                null_mut(),
                null_mut(),
            ) == 0
            {
                return Err(err());
            }
            startup.lpAttributeList = list;
            startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            flags |= EXTENDED_STARTUPINFO_PRESENT;
        }
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessW(
            executable.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            i32::from(capture.is_some()),
            flags,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &startup.StartupInfo,
            &mut pi,
        ) == 0
        {
            return Err(err());
        }
        drop(attribute);
        drop(inherited);
        let process = Owned(pi.hProcess);
        let thread = Owned(pi.hThread);
        if AssignProcessToJobObject(job.0, process.0) == 0 {
            let e = err();
            TerminateProcess(process.0, 1);
            WaitForSingleObject(process.0, 5000);
            return Err(e);
        }
        if let Some(isolation) = isolation {
            if let Err(error) = isolation.verify_process(process.0) {
                TerminateJobObject(job.0, 1);
                WaitForSingleObject(process.0, 5000);
                return Err(error);
            }
        }
        if ResumeThread(thread.0) == u32::MAX {
            let e = err();
            TerminateJobObject(job.0, 1);
            return Err(e);
        }
        let started = Instant::now();
        let mut last_budget_check = started;
        loop {
            if let Some(cap) = cpu_scratch_cap {
                if last_budget_check.elapsed().as_millis() >= 500 {
                    if let Err(e) = super::windows_sandbox::check_scratch(root, cap) {
                        TerminateJobObject(job.0, 1);
                        WaitForSingleObject(process.0, 5000);
                        return Err(e);
                    }
                    last_budget_check = Instant::now();
                }
            }
            if capture.is_some_and(|p| {
                [p.to_owned(), p.with_extension("stderr.log")]
                    .iter()
                    .any(|f| std::fs::metadata(f).is_ok_and(|m| m.len() > 4 << 20))
            }) {
                TerminateJobObject(job.0, 1);
                WaitForSingleObject(process.0, 5000);
                return Err(Error::Limit);
            }
            if cancelled() || started.elapsed() >= timeout {
                let cancel = started.elapsed() < timeout;
                TerminateJobObject(job.0, 1);
                WaitForSingleObject(process.0, 5000);
                return Err(if cancel {
                    Error::Cancelled
                } else {
                    Error::Timeout
                });
            }
            match WaitForSingleObject(process.0, 25) {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if GetExitCodeProcess(process.0, &mut code) == 0 {
                        return Err(err());
                    }
                    return if code == 0 {
                        if let Some(cap) = cpu_scratch_cap {
                            super::windows_sandbox::check_scratch(root, cap)?;
                        }
                        Ok(())
                    } else {
                        Err(Error::Failed(code))
                    };
                }
                WAIT_TIMEOUT => {}
                _ => return Err(err()),
            }
        }
    } // Closing job terminates remaining descendants.
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(s: &str) -> String {
        String::from_utf16(&quote(&s.encode_utf16().collect::<Vec<_>>()).unwrap()).unwrap()
    }
    #[test]
    fn quotes_spaces_quotes_and_trailing_slash() {
        assert_eq!(q(""), "\"\"");
        assert_eq!(q("a b"), "\"a b\"");
        assert_eq!(q("a\"b"), "\"a\\\"b\"");
        assert_eq!(q("a\\"), "\"a\\\\\"");
        assert!(matches!(quote(&[0]), Err(Error::Invalid)));
    }

    #[test]
    fn windows_plan_paths_are_bound_to_staging_root() {
        let root = Path::new(r"C:\ovg\job");
        assert_eq!(
            localize_work_path(root, OsStr::new("/work/images")).unwrap(),
            root.join("images").into_os_string()
        );
        assert_eq!(
            localize_work_path(root, OsStr::new("/work")).unwrap(),
            root.as_os_str().to_owned()
        );
        assert_eq!(
            localize_work_path(root, OsStr::new("--output_path")).unwrap(),
            OsStr::new("--output_path")
        );
        assert!(localize_work_path(root, OsStr::new("/work/../outside")).is_err());
        assert_eq!(
            localize_work_path(root, OsStr::new("/workspace/input")).unwrap(),
            OsStr::new("/workspace/input")
        );
    }

    #[cfg(windows)]
    struct Temp(std::path::PathBuf);
    #[cfg(windows)]
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("ovg-win-prepare-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&p).unwrap();
            Self(p.canonicalize().unwrap())
        }
    }
    #[cfg(windows)]
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[cfg(windows)]
    fn test_limits() -> Limits {
        Limits {
            timeout: std::time::Duration::from_secs(5),
            address_space_bytes: 1 << 30,
            max_file_bytes: 1 << 20,
            input_bytes: 1 << 20,
        }
    }
    #[cfg(windows)]
    #[test]
    fn sparse_fingerprint_binds_all_model_files_and_rejects_ambiguity() {
        use std::fs;
        let root = Temp::new();
        let model = root.0.join("sparse/0");
        fs::create_dir_all(&model).unwrap();
        for name in [
            "cameras.bin",
            "images.bin",
            "points3D.bin",
            "rigs.bin",
            "frames.bin",
        ] {
            fs::write(model.join(name), name.as_bytes()).unwrap();
        }
        let first = sparse_model_fingerprint(&root.0, 0, 1000, || false).unwrap();
        fs::write(model.join("frames.bin"), b"changed").unwrap();
        let second = sparse_model_fingerprint(&root.0, 0, 1000, || false).unwrap();
        assert_ne!(first, second);
        assert!(matches!(
            sparse_model_fingerprint(&root.0, 0, 1, || false),
            Err(Error::Limit)
        ));
        assert!(matches!(
            sparse_model_fingerprint(&root.0, 0, 1000, || true),
            Err(Error::Cancelled)
        ));
        fs::create_dir(root.0.join("sparse/1")).unwrap();
        assert!(matches!(
            sparse_model_fingerprint(&root.0, 0, 1000, || false),
            Err(Error::Invalid)
        ));
        fs::remove_dir(root.0.join("sparse/1")).unwrap();
        fs::remove_file(model.join("images.bin")).unwrap();
        assert!(matches!(
            sparse_model_fingerprint(&root.0, 0, 1000, || false),
            Err(Error::Invalid)
        ));
    }
    #[cfg(windows)]
    #[test]
    fn prepared_candidate_checks_camera_dimensions_and_model_integrity() {
        use std::{fs, sync::atomic::AtomicBool};
        let root = Temp::new();
        for rel in ["dense/images", "dense/sparse", "model-text"] {
            fs::create_dir_all(root.0.join(rel)).unwrap();
        }
        for name in ["cameras.bin", "images.bin", "points3D.bin"] {
            fs::write(root.0.join("dense/sparse").join(name), b"fixture").unwrap();
        }
        fs::write(
            root.0.join("model-text/cameras.txt"),
            "1 PINHOLE 9 7 5 5 4.5 3.5\n",
        )
        .unwrap();
        fs::write(
            root.0.join("model-text/images.txt"),
            "1 1 0 0 0 0 0 0 1 image_000001.jpg\n\n2 1 0 0 0 -1 0 0 1 image_000002.jpg\n\n",
        )
        .unwrap();
        fs::write(root.0.join("model-text/points3D.txt"), "# fixture\n").unwrap();
        let jpeg = [
            0xffu8, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 7, 0, 9, 1, 1, 0x11, 0,
        ];
        for name in ["image_000001.jpg", "image_000002.jpg"] {
            fs::write(root.0.join("dense/images").join(name), jpeg).unwrap();
        }
        let model = validate_prepared_output(&root.0, 2, test_limits(), &mut || false).unwrap();
        assert_eq!(model.views.len(), 2);
        assert!(validate_prepared_output(&root.0, 3, test_limits(), &mut || false).is_err());
        let cancel = AtomicBool::new(false);
        let digest = super::super::flight::model_digest(&root.0, &model.views, &cancel).unwrap();
        assert!(super::super::flight::reopen_model(&root.0, &digest, 2, &cancel).is_ok());
        let extra = root.0.join("dense/images/extra.jpg");
        fs::write(&extra, jpeg).unwrap();
        assert!(validate_prepared_output(&root.0, 2, test_limits(), &mut || false).is_err());
        fs::remove_file(extra).unwrap();
        let mut wrong = jpeg;
        wrong[10] = 8;
        fs::write(root.0.join("dense/images/image_000001.jpg"), wrong).unwrap();
        assert!(validate_prepared_output(&root.0, 2, test_limits(), &mut || false).is_err());
        assert!(super::super::flight::reopen_model(&root.0, &digest, 2, &cancel).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn preflight_refuses_cancelled_or_unapproved_pack_without_creating_outputs() {
        use std::{
            fs,
            sync::atomic::{AtomicBool, Ordering},
        };
        let root = Temp::new();
        let pack = Temp::new();
        let binary = pack.0.join("colmap.exe");
        fs::write(&binary, b"not a real executable").unwrap();
        let pack = ApprovedPack {
            binary,
            sha256: "a".repeat(64),
        };
        let config = colmap::Config {
            image_count: 2,
            max_image_side: 1200,
            threads: 2,
            device: Device::Cpu,
            gpu_index: None,
            pairing: colmap::Pairing::Sequential { overlap: 1 },
        };
        let cancel = AtomicBool::new(true);
        let manifest = "b".repeat(64);
        let sparse = "c".repeat(64);
        assert!(matches!(
            prepare_ortho_candidate(
                &root.0,
                &pack,
                &config,
                test_limits(),
                &manifest,
                0,
                &sparse,
                1,
                &cancel
            ),
            Err(Error::Cancelled)
        ));
        cancel.store(false, Ordering::Release);
        assert!(matches!(
            prepare_ortho_candidate(
                &root.0,
                &pack,
                &config,
                test_limits(),
                &manifest,
                0,
                &sparse,
                1,
                &cancel
            ),
            Err(Error::Pack(_))
        ));
        assert!(!root.0.join("dense").exists());
        assert!(!root.0.join("model-text").exists());
    }
}
