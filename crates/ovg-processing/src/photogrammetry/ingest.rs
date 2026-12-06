//! Register referenced JPEGs or stage a private immutable copy, without decoding full images.
//! Trusted local file-picker paths only; the same SHA256 manifest binds both modes.
use super::images::{self, Dimensions, Limits};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Io(std::io::Error),
    Header(images::Error),
    Changed,
    Cancelled,
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub source: PathBuf,
    pub sha256: String,
    pub bytes: u64,
    pub dimensions: Dimensions,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub header: Limits,
}
pub fn stage_jpeg(root: &Path, paths: &[PathBuf], p: Policy) -> Result<Vec<Entry>, Error> {
    stage_jpeg_controlled(root, paths, p, || false, |_, _| {})
}
/// Progress reports completed files and bytes copied; caller owns partial-directory cleanup.
pub fn stage_jpeg_controlled(
    root: &Path,
    paths: &[PathBuf],
    p: Policy,
    cancelled: impl FnMut() -> bool,
    progress: impl FnMut(usize, u64),
) -> Result<Vec<Entry>, Error> {
    register_jpeg(root, paths, p, true, cancelled, progress).map(|(entries, _)| entries)
}
/// Hash and stage in one streaming pass, returning the exact manifest digest.
pub fn stage_jpeg_with_digest(
    root: &Path,
    paths: &[PathBuf],
    p: Policy,
    cancelled: impl FnMut() -> bool,
    progress: impl FnMut(usize, u64),
) -> Result<(Vec<Entry>, String), Error> {
    register_jpeg(root, paths, p, true, cancelled, progress)
}
/// Reference-only registration: read and hash originals, store only manifest and native paths.
/// No JPEG copies, links or permission changes. The worker later receives a private snapshot.
pub fn reference_jpeg_controlled(
    root: &Path,
    paths: &[PathBuf],
    p: Policy,
    cancelled: impl FnMut() -> bool,
    progress: impl FnMut(usize, u64),
) -> Result<(Vec<Entry>, String), Error> {
    register_jpeg(root, paths, p, false, cancelled, progress)
}
fn plain_file(path: &Path) -> Result<fs::Metadata, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.file_type().is_symlink() {
        return Err(Error::Invalid);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::Invalid);
        }
    }
    Ok(m)
}
fn register_jpeg(
    root: &Path,
    paths: &[PathBuf],
    p: Policy,
    copy: bool,
    mut cancelled: impl FnMut() -> bool,
    mut progress: impl FnMut(usize, u64),
) -> Result<(Vec<Entry>, String), Error> {
    if !root.is_absolute()
        || paths.len() < 2
        || paths.len() > p.max_files
        || p.max_files > 100_000
        || p.max_file_bytes == 0
        || p.max_file_bytes > 1024 * 1024 * 1024
        || p.max_total_bytes == 0
        || p.header.max_header_bytes == 0
        || p.header.max_header_bytes > 4 * 1024 * 1024
    {
        return Err(Error::Invalid);
    }
    let mut entries = Vec::with_capacity(paths.len());
    let mut total = 0u64;
    let mut seen = std::collections::BTreeSet::new();
    // Preflight before creating a new job; partial stage never becomes a usable job.
    for path in paths {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let m = plain_file(path)?;
        let path = path.canonicalize()?;
        if !seen.insert(path.clone()) {
            return Err(Error::Invalid);
        }
        if m.len() == 0 || m.len() > p.max_file_bytes {
            return Err(Error::Limit);
        }
        total = total.checked_add(m.len()).ok_or(Error::Limit)?;
        if total > p.max_total_bytes {
            return Err(Error::Limit);
        }
        let mut head = Vec::new();
        File::open(&path)?
            .take(p.header.max_header_bytes as u64)
            .read_to_end(&mut head)?;
        let dimensions = images::jpeg_dimensions(&head, p.header).map_err(Error::Header)?;
        entries.push(Entry {
            name: format!("image_{:06}.jpg", entries.len() + 1),
            source: path,
            sha256: String::new(),
            bytes: m.len(),
            dimensions,
        });
    }
    fs::create_dir(root)?;
    if copy {
        fs::create_dir(root.join("images"))?;
        fs::create_dir(root.join("sparse"))?;
    }
    let mut copied = 0u64;
    for (i, e) in entries.iter_mut().enumerate() {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let mut src = File::open(&e.source)?;
        let mut dst = if copy {
            Some(
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(root.join("images").join(&e.name))?,
            )
        } else {
            None
        };
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut b = [0u8; 64 * 1024];
        loop {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let k = src.read(&mut b)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > e.bytes {
                return Err(Error::Changed);
            }
            h.update(&b[..k]);
            if let Some(dst) = dst.as_mut() {
                dst.write_all(&b[..k])?;
            }
            copied = copied.checked_add(k as u64).ok_or(Error::Limit)?;
            progress(i, copied);
        }
        if n != e.bytes {
            return Err(Error::Changed);
        }
        if let Some(dst) = dst {
            dst.sync_all()?;
        }
        e.sha256 = format!("{:x}", h.finalize());
        let mut header = Vec::new();
        let image_path = if copy {
            root.join("images").join(&e.name)
        } else {
            e.source.clone()
        };
        if plain_file(&image_path)?.len() != e.bytes {
            return Err(Error::Changed);
        }
        File::open(image_path)?
            .take(p.header.max_header_bytes as u64)
            .read_to_end(&mut header)?;
        if images::jpeg_dimensions(&header, p.header).map_err(Error::Header)? != e.dimensions {
            return Err(Error::Changed);
        }
        progress(i + 1, copied);
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let manifest: Vec<StageRecord> = entries
        .iter()
        .map(|e| StageRecord {
            name: e.name.clone(),
            sha256: e.sha256.clone(),
            bytes: e.bytes,
            width: e.dimensions.width,
            height: e.dimensions.height,
        })
        .collect();
    let json = serde_json::to_vec(&manifest).map_err(|_| Error::Invalid)?;
    if json.len() > 32 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    if !copy {
        // The sidecar is native-only; paths never cross the WebView contract.
        let references = entries.iter().map(|e| &e.source).collect::<Vec<_>>();
        let paths_json = serde_json::to_vec(&references).map_err(|_| Error::Invalid)?;
        if paths_json.len() > 8 << 20 {
            return Err(Error::Limit);
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join("source-paths.json"))?;
        f.write_all(&paths_json)?;
        f.sync_all()?;
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("input-manifest.json"))?;
    f.write_all(&json)?;
    f.sync_all()?;
    Ok((entries, format!("{:x}", Sha256::digest(&json))))
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StageRecord {
    pub(super) name: String,
    pub(super) sha256: String,
    pub(super) bytes: u64,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) fn read_manifest(
    root: &Path,
    expected_count: u32,
    max_total_bytes: u64,
) -> Result<(Vec<StageRecord>, String, u64), Error> {
    if !(2..=100_000).contains(&expected_count) || max_total_bytes == 0 {
        return Err(Error::Invalid);
    }
    let p = root.join("input-manifest.json");
    let meta = plain_file(&p)?;
    if meta.len() > 32 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let mut data = Vec::new();
    File::open(p)?
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    if data.len() > 32 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let rows: Vec<StageRecord> = serde_json::from_slice(&data).map_err(|_| Error::Invalid)?;
    if rows.len() != expected_count as usize {
        return Err(Error::Invalid);
    }
    let mut total = 0u64;
    for (i, r) in rows.iter().enumerate() {
        if r.name != format!("image_{:06}.jpg", i + 1)
            || !super::digest(&r.sha256)
            || r.bytes == 0
            || r.bytes > 1024 * 1024 * 1024
            || r.width == 0
            || r.height == 0
        {
            return Err(Error::Invalid);
        }
        total = total.checked_add(r.bytes).ok_or(Error::Limit)?;
        if total > max_total_bytes {
            return Err(Error::Limit);
        }
    }
    Ok((rows, format!("{:x}", Sha256::digest(&data)), total))
}
fn verify_files(
    rows: &[StageRecord],
    paths: &[PathBuf],
    mut cancelled: impl FnMut() -> bool,
) -> Result<(), Error> {
    if rows.len() != paths.len() {
        return Err(Error::Invalid);
    }
    for (r, p) in rows.iter().zip(paths) {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        if plain_file(p)?.len() != r.bytes {
            return Err(Error::Changed);
        }
        let mut f = File::open(p)?;
        let mut h = Sha256::new();
        let mut buf = [0; 64 * 1024];
        let mut n = 0u64;
        loop {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let k = f.read(&mut buf)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > r.bytes {
                return Err(Error::Changed);
            }
            h.update(&buf[..k]);
        }
        if n != r.bytes || format!("{:x}", h.finalize()) != r.sha256 {
            return Err(Error::Changed);
        }
    }
    Ok(())
}
/// Cheap metadata validation for a reference catalog. None denotes the legacy copied input.
/// A corrupt or missing original is an error; never silently fall back to an unrelated file.
pub fn reference_paths(
    root: &Path,
    count: u32,
    bytes: u64,
    expected_digest: &str,
) -> Result<Option<Vec<PathBuf>>, Error> {
    let sidecar = root.join("source-paths.json");
    match fs::symlink_metadata(&sidecar) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(_) => {}
    }
    if plain_file(&sidecar)?.len() > 8 << 20 || root.join("images").exists() {
        return Err(Error::Invalid);
    }
    let mut data = Vec::new();
    File::open(&sidecar)?
        .take((8 << 20) + 1)
        .read_to_end(&mut data)?;
    if data.len() > 8 << 20 {
        return Err(Error::Limit);
    }
    let paths: Vec<PathBuf> = serde_json::from_slice(&data).map_err(|_| Error::Invalid)?;
    let (rows, digest, total) = read_manifest(root, count, bytes)?;
    if digest != expected_digest || total != bytes || paths.len() != rows.len() {
        return Err(Error::Changed);
    }
    let canonical_root = root.canonicalize()?;
    let mut seen = std::collections::BTreeSet::new();
    for (path, row) in paths.iter().zip(&rows) {
        if !path.is_absolute() || plain_file(path)?.len() != row.bytes {
            return Err(Error::Changed);
        }
        let canonical = path.canonicalize()?;
        if canonical != *path || canonical.starts_with(&canonical_root) || !seen.insert(canonical) {
            return Err(Error::Invalid);
        }
    }
    Ok(Some(paths))
}
/// Full original-image verification before creating a worker snapshot.
pub fn verify_referenced(
    root: &Path,
    count: u32,
    bytes: u64,
    expected_digest: &str,
    cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<PathBuf>>, Error> {
    let Some(paths) = reference_paths(root, count, bytes, expected_digest)? else {
        return Ok(None);
    };
    let (rows, digest, total) = read_manifest(root, count, bytes)?;
    if digest != expected_digest || total != bytes {
        return Err(Error::Changed);
    }
    verify_files(&rows, &paths, cancelled)?;
    Ok(Some(paths))
}
/// Verify a completed private snapshot. Hashes establish consistency, not authorization.
pub fn verify_staged(
    root: &Path,
    expected_count: u32,
    max_total_bytes: u64,
    cancelled: impl FnMut() -> bool,
) -> Result<String, Error> {
    let (rows, digest, _) = read_manifest(root, expected_count, max_total_bytes)?;
    let paths = rows
        .iter()
        .map(|r| root.join("images").join(&r.name))
        .collect::<Vec<_>>();
    verify_files(&rows, &paths, cancelled)?;
    Ok(digest)
}
#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Temp, Vec<PathBuf>) {
        let t = Temp(std::env::temp_dir().join(format!("ovg-ingest-{}", Uuid::new_v4())));
        fs::create_dir(&t.0).unwrap();
        let paths = vec![t.0.join("a.jpg"), t.0.join("b.jpg")];
        let bytes = [
            0xffu8, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 7, 0, 9, 1, 1, 0x11, 0,
        ];
        for p in &paths {
            fs::write(p, bytes).unwrap();
        }
        (t, paths)
    }
    fn policy() -> Policy {
        Policy {
            max_files: 5,
            max_file_bytes: 100,
            max_total_bytes: 200,
            header: Limits {
                max_header_bytes: 100,
                max_side: 32,
                max_pixels: 1024,
            },
        }
    }
    #[test]
    fn staged_names_hash_and_source_unchanged() {
        let (t, paths) = fixture();
        let root = t.0.join("stage");
        let e = stage_jpeg(&root, &paths, policy()).unwrap();
        assert_eq!(e[0].name, "image_000001.jpg");
        assert_eq!(
            e[0].dimensions,
            Dimensions {
                width: 9,
                height: 7
            }
        );
        assert_eq!(e[0].sha256, e[1].sha256);
        assert_eq!(
            fs::read(&paths[0]).unwrap(),
            fs::read(root.join("images/image_000001.jpg")).unwrap()
        );
        assert!(stage_jpeg(&root, &paths, policy()).is_err());
    }
    #[test]
    fn verifies_manifest_and_detects_same_size_tampering() {
        let (t, paths) = fixture();
        let root = t.0.join("stage");
        stage_jpeg(&root, &paths, policy()).unwrap();
        let hash = verify_staged(&root, 2, 200, || false).unwrap();
        assert!(super::super::digest(&hash));
        let file = root.join("images/image_000001.jpg");
        let mut bytes = fs::read(&file).unwrap();
        bytes[6] ^= 1;
        fs::write(file, bytes).unwrap();
        assert!(matches!(
            verify_staged(&root, 2, 200, || false),
            Err(Error::Changed)
        ));
    }
    #[test]
    fn referenced_catalog_has_no_copies_and_preserves_snapshot_identity() {
        let (t, paths) = fixture();
        let root = t.0.join("reference");
        let (_, digest) =
            reference_jpeg_controlled(&root, &paths, policy(), || false, |_, _| {}).unwrap();
        assert!(!root.join("images").exists());
        let bytes = paths.iter().map(|p| fs::metadata(p).unwrap().len()).sum();
        let selected = verify_referenced(&root, 2, bytes, &digest, || false)
            .unwrap()
            .unwrap();
        let work = t.0.join("worker");
        stage_jpeg(&work, &selected, policy()).unwrap();
        assert_eq!(verify_staged(&work, 2, bytes, || false).unwrap(), digest);
        let mut changed = fs::read(&paths[0]).unwrap();
        changed[6] ^= 1;
        fs::write(&paths[0], changed).unwrap();
        assert!(matches!(
            verify_referenced(&root, 2, bytes, &digest, || false),
            Err(Error::Changed)
        ));
        fs::remove_file(&paths[1]).unwrap();
        assert!(reference_paths(&root, 2, bytes, &digest).is_err());
    }
    #[test]
    fn cancellation_does_not_write_completed_manifest() {
        let (t, paths) = fixture();
        let root = t.0.join("stage");
        let stop = std::cell::Cell::new(false);
        let r = stage_jpeg_controlled(
            &root,
            &paths,
            policy(),
            || stop.get(),
            |_, n| {
                if n > 0 {
                    stop.set(true);
                }
            },
        );
        assert!(matches!(r, Err(Error::Cancelled)));
        assert!(!root.join("input-manifest.json").exists());
    }
    #[test]
    fn duplicate_and_total_cap() {
        let (t, paths) = fixture();
        let mut p = policy();
        p.max_total_bytes = 10;
        assert!(matches!(
            stage_jpeg(&t.0.join("a"), &paths, p),
            Err(Error::Limit)
        ));
        assert!(matches!(
            stage_jpeg(
                &t.0.join("b"),
                &[paths[0].clone(), paths[0].clone()],
                policy()
            ),
            Err(Error::Invalid)
        ));
    }
}
