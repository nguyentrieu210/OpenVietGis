//! Windows no-copy image view. File contents are locked against writes/deletes;
//! hard links are created only inside a fresh host-owned temporary directory.
//! The sandbox may only read these aliases, never write the original file objects.
#![cfg(windows)]
use super::{ingest, windows_worker::Error};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
};

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        algorithm: *mut *mut c_void,
        id: *const u16,
        implementation: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(algorithm: *mut c_void, flags: u32) -> i32;
    fn BCryptCreateHash(
        algorithm: *mut c_void,
        hash: *mut *mut c_void,
        object: *mut u8,
        object_len: u32,
        secret: *const u8,
        secret_len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptHashData(hash: *mut c_void, data: *const u8, len: u32, flags: u32) -> i32;
    fn BCryptFinishHash(hash: *mut c_void, out: *mut u8, len: u32, flags: u32) -> i32;
    fn BCryptDestroyHash(hash: *mut c_void) -> i32;
}
struct Algorithm(*mut c_void);
impl Drop for Algorithm {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}
struct Hash(*mut c_void);
impl Drop for Hash {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BCryptDestroyHash(self.0);
            }
        }
    }
}
fn status(n: i32) -> Result<(), Error> {
    if n >= 0 {
        Ok(())
    } else {
        Err(Error::Io(std::io::Error::other(format!(
            "CNG SHA-256 NTSTATUS {n:#x}"
        ))))
    }
}
pub(super) fn hash_locked(
    f: &mut File,
    expected: u64,
    mut cancelled: impl FnMut() -> bool,
    mut progress: impl FnMut(u64),
) -> Result<String, Error> {
    let name = [83u16, 72, 65, 50, 53, 54, 0];
    let mut algorithm = Algorithm(null_mut());
    status(unsafe {
        BCryptOpenAlgorithmProvider(&mut algorithm.0, name.as_ptr(), std::ptr::null(), 0)
    })?;
    let mut hash = Hash(null_mut());
    status(unsafe {
        BCryptCreateHash(
            algorithm.0,
            &mut hash.0,
            null_mut(),
            0,
            std::ptr::null(),
            0,
            0,
        )
    })?;
    f.seek(SeekFrom::Start(0))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.checked_add(n as u64).ok_or(Error::Limit)?;
        if total > expected {
            return Err(Error::SourceChanged);
        }
        status(unsafe { BCryptHashData(hash.0, buf.as_ptr(), n as u32, 0) })?;
        progress(total);
    }
    if total != expected {
        return Err(Error::SourceChanged);
    }
    let mut out = [0u8; 32];
    status(unsafe { BCryptFinishHash(hash.0, out.as_mut_ptr(), 32, 0) })?;
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    volume: u32,
    high: u32,
    low: u32,
}
fn identity(f: &File) -> Result<Identity, Error> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle() as HANDLE, &mut info) } == 0 {
        return Err(Error::Io(std::io::Error::last_os_error()));
    }
    if info.dwFileAttributes & 0x400 != 0 || info.dwFileAttributes & 0x10 != 0 {
        return Err(Error::SourceChanged);
    }
    Ok(Identity {
        volume: info.dwVolumeSerialNumber,
        high: info.nFileIndexHigh,
        low: info.nFileIndexLow,
    })
}
pub(super) struct ReadOnlyView {
    root: PathBuf,
    files: Vec<PathBuf>,
    leases: Vec<File>,
    ids: Vec<Identity>,
    manifest: Vec<u8>,
}
impl ReadOnlyView {
    pub(super) fn create(
        source: &Path,
        job: &Path,
        count: u32,
        bytes: u64,
        digest: &str,
        mut cancelled: impl FnMut() -> bool,
        mut progress: impl FnMut(u64),
    ) -> Result<Self, Error> {
        let (rows, found, total) =
            ingest::read_manifest(source, count, bytes).map_err(|_| Error::SourceChanged)?;
        if found != digest || total != bytes {
            return Err(Error::SourceChanged);
        }
        let manifest_path = source.join("input-manifest.json");
        let mut manifest = Vec::new();
        File::open(&manifest_path)?
            .take((32 << 20) + 1)
            .read_to_end(&mut manifest)?;
        if manifest.len() > 32 << 20 || format!("{:x}", Sha256::digest(&manifest)) != digest {
            return Err(Error::SourceChanged);
        }
        let paths = ingest::reference_paths(source, count, bytes, digest)
            .map_err(|_| Error::SourceChanged)?
            .unwrap_or_else(|| {
                rows.iter()
                    .map(|r| source.join("images").join(&r.name))
                    .collect()
            });
        if paths.len() != rows.len() {
            return Err(Error::SourceChanged);
        }
        let parent = job.parent().ok_or(Error::Invalid)?.canonicalize()?;
        let root = parent.join(format!(".read-view-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&root)?;
        let mut view = Self {
            root: root.clone(),
            files: Vec::new(),
            leases: Vec::new(),
            ids: Vec::new(),
            manifest,
        };
        view.root = root.canonicalize()?;
        if view.root.starts_with(source) || source.starts_with(&view.root) {
            return Err(Error::Invalid);
        }
        let mut done = 0u64;
        let mut seen = std::collections::BTreeSet::new();
        for (path, row) in paths.iter().zip(&rows) {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let m = fs::symlink_metadata(path).map_err(|_| Error::SourceChanged)?;
            if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() != row.bytes {
                return Err(Error::SourceChanged);
            }
            let path = path.canonicalize().map_err(|_| Error::SourceChanged)?;
            if path.starts_with(job) || path.starts_with(&view.root) || !seen.insert(path.clone()) {
                return Err(Error::SourceChanged);
            }
            let mut lease = OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&path)
                .map_err(|e| {
                    if matches!(e.raw_os_error(), Some(32 | 33)) {
                        Error::SourceBusy
                    } else {
                        Error::SourceChanged
                    }
                })?;
            let id = identity(&lease)?;
            if lease.metadata()?.len() != row.bytes {
                return Err(Error::SourceChanged);
            }
            let hash = hash_locked(&mut lease, row.bytes, &mut cancelled, |n| {
                progress(done.saturating_add(n))
            })?;
            if hash != row.sha256 {
                return Err(Error::SourceChanged);
            }
            let alias = view.root.join(&row.name);
            // No copy fallback. Cross-volume, unsupported filesystem, or blocked link fails closed.
            fs::hard_link(&path, &alias).map_err(|e| {
                eprintln!("photo read-only view link: {e:?}");
                Error::NoCopyUnsupported
            })?;
            view.files.push(alias.clone());
            let linked = File::open(&alias)?;
            if identity(&linked)? != id {
                return Err(Error::SourceChanged);
            }
            drop(linked);
            view.leases.push(lease);
            view.ids.push(id);
            done = done.checked_add(row.bytes).ok_or(Error::Limit)?;
            progress(done);
        }
        if done != bytes || cancelled() {
            return Err(Error::Cancelled);
        }
        view.check()?;
        Ok(view)
    }
    pub(super) fn images(&self) -> &Path {
        &self.root
    }
    pub(super) fn files(&self) -> &[PathBuf] {
        &self.files
    }
    pub(super) fn manifest(&self) -> &[u8] {
        &self.manifest
    }
    pub(super) fn check(&self) -> Result<(), Error> {
        if fs::symlink_metadata(&self.root)?.file_attributes() & 0x400 != 0
            || self.files.len() != self.leases.len()
        {
            return Err(Error::Invalid);
        }
        let mut count = 0usize;
        for entry in fs::read_dir(&self.root)? {
            let p = entry?.path();
            if !self.files.contains(&p) {
                return Err(Error::Invalid);
            }
            count += 1;
        }
        if count != self.files.len() {
            return Err(Error::SourceChanged);
        }
        for ((p, lease), id) in self.files.iter().zip(&self.leases).zip(&self.ids) {
            if identity(lease)? != *id || identity(&File::open(p)?)? != *id {
                return Err(Error::SourceChanged);
            }
        }
        Ok(())
    }
}
impl Drop for ReadOnlyView {
    fn drop(&mut self) {
        // AppContainer grants must have been revoked before this guard is dropped.
        self.leases.clear();
        for p in &self.files {
            if let Err(e) = fs::remove_file(p) {
                eprintln!("photo alias cleanup: {e:?}");
            }
        }
        let _ = fs::remove_dir(&self.root);
    }
}
