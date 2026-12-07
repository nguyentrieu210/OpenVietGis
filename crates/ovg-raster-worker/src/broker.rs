//! Read-only GDAL virtual file of one pinned cloud object (SPEC 103 FR-004). The worker has no
//! network access or credentials: each read is a request frame to the parent API on stdout
//! (`R`, u64 LE offset, u32 LE length ≤ 1 MiB) answered on stdin (u32 LE length, bytes). The
//! parent pins every range to the verified ETag and enforces the byte, request and time budget.
use std::ffi::{c_char, c_int, c_void, CStr};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use gdal_sys::{vsi_l_offset, VSIStatBufL};

use crate::Result;

/// `'static`: GDAL keeps this pointer, not a copy (`VSIPluginFilesystemHandler::m_Prefix`).
const PREFIX: &CStr = c"/vsiovgbroker/";
pub(crate) const PATH: &str = "/vsiovgbroker/source.tif";
const CHUNK: usize = 1024 * 1024;
static SIZE: OnceLock<u64> = OnceLock::new();
static PIPE: Mutex<()> = Mutex::new(());
/// The level the brokered source was published from, reported with the worker output.
pub(crate) static LEVEL: OnceLock<serde_json::Value> = OnceLock::new();

struct Handle {
    offset: u64,
    eof: bool,
}

pub(crate) fn is_source(path: &Path) -> bool {
    path == Path::new(PATH)
}

fn size() -> u64 {
    SIZE.get().copied().unwrap_or(0)
}

/// GDAL passes the name with or without the prefix depending on the entry point.
unsafe fn ours(name: *const c_char) -> bool {
    !name.is_null() && {
        let name = CStr::from_ptr(name).to_bytes();
        name == PATH.as_bytes() || name == b"source.tif"
    }
}

/// One exact range from the parent; any short or failed answer fails the read.
fn fetch(offset: u64, out: &mut [u8]) -> bool {
    let Ok(_pipe) = PIPE.lock() else {
        return false;
    };
    let mut frame = [0u8; 13];
    frame[0] = b'R';
    frame[1..9].copy_from_slice(&offset.to_le_bytes());
    frame[9..].copy_from_slice(&(out.len() as u32).to_le_bytes());
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(&frame)
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return false;
    }
    let mut stdin = std::io::stdin().lock();
    let mut length = [0u8; 4];
    stdin.read_exact(&mut length).is_ok()
        && u32::from_le_bytes(length) as usize == out.len()
        && stdin.read_exact(out).is_ok()
}

unsafe extern "C" fn open(
    _: *mut c_void,
    name: *const c_char,
    access: *const c_char,
) -> *mut c_void {
    let read_only = !access.is_null() && {
        let access = CStr::from_ptr(access).to_bytes();
        access.first() == Some(&b'r') && !access.contains(&b'+')
    };
    if !ours(name) || !read_only {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Handle {
        offset: 0,
        eof: false,
    }))
    .cast()
}

unsafe extern "C" fn stat(
    _: *mut c_void,
    name: *const c_char,
    buf: *mut VSIStatBufL,
    _: c_int,
) -> c_int {
    if !ours(name) || buf.is_null() {
        return -1;
    }
    // gdal-sys leaves the platform stat struct opaque: GDAL fills `struct stat64` on Linux.
    #[cfg(target_os = "linux")]
    let buf = buf.cast::<libc::stat64>();
    #[cfg(not(target_os = "linux"))]
    let buf = buf.cast::<libc::stat>();
    std::ptr::write_bytes(buf, 0, 1);
    (*buf).st_size = size() as _;
    (*buf).st_mode = 0o100444 as _;
    0
}

unsafe extern "C" fn read(file: *mut c_void, buf: *mut c_void, each: usize, count: usize) -> usize {
    let handle = &mut *file.cast::<Handle>();
    let Some(wanted) = each.checked_mul(count).filter(|_| each > 0) else {
        return 0;
    };
    let length = (wanted as u64).min(size().saturating_sub(handle.offset)) as usize;
    if length == 0 || buf.is_null() {
        handle.eof = true;
        return 0;
    }
    let out = std::slice::from_raw_parts_mut(buf.cast::<u8>(), length);
    let mut done = 0;
    while done < length {
        let n = (length - done).min(CHUNK);
        if !fetch(handle.offset + done as u64, &mut out[done..done + n]) {
            break;
        }
        done += n;
    }
    handle.offset += done as u64;
    handle.eof = done < wanted;
    done / each
}

unsafe extern "C" fn seek(file: *mut c_void, offset: vsi_l_offset, whence: c_int) -> c_int {
    let handle = &mut *file.cast::<Handle>();
    let base = match whence {
        0 => 0,
        1 => handle.offset,
        2 => size(),
        _ => return -1,
    };
    handle.offset = base.saturating_add(offset);
    handle.eof = false;
    0
}

unsafe extern "C" fn tell(file: *mut c_void) -> vsi_l_offset {
    (*file.cast::<Handle>()).offset
}

unsafe extern "C" fn eof(file: *mut c_void) -> c_int {
    c_int::from((*file.cast::<Handle>()).eof)
}

unsafe extern "C" fn close(file: *mut c_void) -> c_int {
    drop(Box::from_raw(file.cast::<Handle>()));
    0
}

/// Register the brokered object of `size` bytes and return its GDAL path.
pub(crate) fn install(size: u64) -> Result<&'static str> {
    if size == 0 || SIZE.set(size).is_err() {
        return Err("Invalid brokered raster size".into());
    }
    // SAFETY: the callbacks only touch handles they created; GDAL keeps its own copy of the
    // struct, which this one-shot process never frees.
    let status = unsafe {
        let cb = gdal_sys::VSIAllocFilesystemPluginCallbacksStruct();
        if cb.is_null() {
            return Err("Range broker unavailable".into());
        }
        (*cb).open = Some(open);
        (*cb).stat = Some(stat);
        (*cb).read = Some(read);
        (*cb).seek = Some(seek);
        (*cb).tell = Some(tell);
        (*cb).eof = Some(eof);
        (*cb).close = Some(close);
        // GDAL caches reads in 64 KiB blocks, so IFD and tile reads are not repeated.
        (*cb).nBufferSize = 64 * 1024;
        (*cb).nCacheSize = 16 * 1024 * 1024;
        gdal_sys::VSIInstallPluginHandler(PREFIX.as_ptr(), cb)
    };
    if status != 0 {
        return Err("Range broker unavailable".into());
    }
    Ok(PATH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn only_the_one_brokered_name_is_served() {
        let full = CString::new(PATH).unwrap();
        let bare = CString::new("source.tif").unwrap();
        let other = CString::new("/vsiovgbroker/source.tif.ovr").unwrap();
        unsafe {
            assert!(ours(full.as_ptr()) && ours(bare.as_ptr()));
            assert!(!ours(other.as_ptr()) && !ours(std::ptr::null()));
        }
        assert!(is_source(Path::new(PATH)) && !is_source(Path::new("source.tif")));
    }
}
