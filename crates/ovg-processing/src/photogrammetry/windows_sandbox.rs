//! Windows CPU preview isolation. No network capabilities are granted.
//! The caller owns the scratch directory; the package must have been verified.
#![cfg(windows)]
use super::windows_worker::Error;
use std::{
    fs,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, HANDLE},
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
            GetSecurityInfo, SetEntriesInAclW, SetNamedSecurityInfoW, SetSecurityInfo,
            EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SDDL_REVISION_1,
            SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        },
        FreeSid, GetSecurityDescriptorSacl, GetTokenInformation,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile},
        TokenIsAppContainer, ACL, DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, PSID,
        SECURITY_CAPABILITIES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
    },
    Storage::FileSystem::{GetDiskFreeSpaceExW, FILE_FLAG_BACKUP_SEMANTICS},
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::OpenProcessToken,
    },
};
pub const DISK_RESERVE: u64 = 2 << 30;
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
fn win_error() -> Error {
    Error::Io(std::io::Error::last_os_error())
}
fn code(n: u32) -> Result<(), Error> {
    if n == 0 {
        Ok(())
    } else {
        Err(Error::Io(std::io::Error::from_raw_os_error(n as i32)))
    }
}
struct Local(*mut core::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}
pub fn available_disk(path: &Path) -> Result<u64, Error> {
    let mut free = 0;
    if unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, null_mut(), null_mut()) } == 0 {
        return Err(win_error());
    }
    Ok(free)
}
pub fn available_memory() -> Result<u64, Error> {
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(win_error());
    }
    Ok(status.ullAvailPhys)
}
/// Bound the staged tree, reject junctions and other reparse points; reserve OS space.
/// This is monitored, not an NTFS hard quota. Use only in the local preview.
pub(super) fn check_scratch(root: &Path, cap: u64) -> Result<(), Error> {
    if available_disk(root)? < DISK_RESERVE {
        return Err(Error::Limit);
    }
    let mut dirs = vec![root.to_owned()];
    let mut bytes = 0u64;
    let mut count = 0usize;
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let m = fs::symlink_metadata(item.path())?;
            count += 1;
            if count > 30000 || m.file_attributes() & 0x400 != 0 {
                return Err(Error::Limit);
            }
            if m.is_dir() {
                dirs.push(item.path())
            } else if m.is_file() {
                bytes = bytes.checked_add(m.len()).ok_or(Error::Limit)?;
                if bytes > cap {
                    return Err(Error::Limit);
                }
            } else {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(())
}
fn change_acl(path: &Path, sid: PSID, grant: bool, access: u32) -> Result<(), Error> {
    let name = wide(path);
    let mut acl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    unsafe {
        code(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        ))?;
        let _descriptor = Local(descriptor);
        // A NULL DACL grants everyone full access; do not use such a path.
        if acl.is_null() {
            return Err(Error::Invalid);
        }
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: access,
            grfAccessMode: if grant { GRANT_ACCESS } else { REVOKE_ACCESS },
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        };
        let mut result = null_mut();
        code(SetEntriesInAclW(1, &entry, acl, &mut result))?;
        let _result = Local(result.cast());
        code(SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            result,
            null(),
        ))
    }
}
/// Exact, non-inheriting ACE. A directory is opened with MAXIMUM_ALLOWED so
/// SetSecurityInfo will not propagate its existing inherited ACEs to hard links.
/// File metadata access (READ_CONTROL | WRITE_DAC) does not request data writes.
fn change_acl_exact(path: &Path, sid: PSID, grant: bool, directory: bool) -> Result<(), Error> {
    let mut opts = fs::OpenOptions::new();
    opts.access_mode(if directory { 0x02000000 } else { 0x00060000 })
        .share_mode(7);
    if directory {
        opts.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    let f = opts.open(path)?;
    let handle = f.as_raw_handle() as HANDLE;
    let mut acl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    unsafe {
        code(GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        ))?;
        let _descriptor = Local(descriptor);
        if acl.is_null() {
            return Err(Error::Invalid);
        }
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: if directory { 0x001200a9 } else { 0x00120089 },
            grfAccessMode: if grant { GRANT_ACCESS } else { REVOKE_ACCESS },
            grfInheritance: 0,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        };
        let mut result = null_mut();
        code(SetEntriesInAclW(1, &entry, acl, &mut result))?;
        let _result = Local(result.cast());
        code(SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            result,
            null(),
        ))
    }
}
fn mark_low_integrity(path: &Path) -> Result<(), Error> {
    let sddl: Vec<u16> = "S:(ML;OICI;NW;;;LW)"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut descriptor = null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(win_error());
        }
        let _desc = Local(descriptor);
        let mut sacl = null_mut();
        let mut present = 0;
        let mut defaulted = 0;
        if GetSecurityDescriptorSacl(descriptor, &mut present, &mut sacl, &mut defaulted) == 0
            || present == 0
            || sacl.is_null()
        {
            return Err(win_error());
        }
        code(SetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null(),
            sacl,
        ))
    }
}
pub(super) struct Container {
    profile: Vec<u16>,
    sid: PSID,
    root: PathBuf,
    pack: PathBuf,
    read_dir: Option<PathBuf>,
    read_files: Vec<PathBuf>,
}
impl Container {
    pub(super) fn new(root: &Path, binary: &Path) -> Result<Self, Error> {
        let root = root.canonicalize()?;
        let pack = binary
            .parent()
            .and_then(Path::parent)
            .ok_or(Error::Invalid)?
            .canonicalize()?;
        if root.starts_with(&pack)
            || pack.starts_with(&root)
            || binary.file_name() != Some(std::ffi::OsStr::new("colmap.exe"))
        {
            return Err(Error::Invalid);
        }
        if binary.parent().and_then(Path::file_name) != Some(std::ffi::OsStr::new("bin")) {
            return Err(Error::Invalid);
        }
        let profile: Vec<u16> = format!("OpenVietGIS.Photo.{}", uuid::Uuid::new_v4().simple())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut sid = null_mut();
        let hr = unsafe {
            CreateAppContainerProfile(
                profile.as_ptr(),
                profile.as_ptr(),
                profile.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        if hr < 0 || sid.is_null() {
            return Err(Error::Io(std::io::Error::other(format!(
                "AppContainer profile HRESULT {hr:#x}"
            ))));
        }
        let this = Self {
            profile,
            sid,
            root,
            pack,
            read_dir: None,
            read_files: Vec::new(),
        };
        // File generic read+execute, never write on the provider. Scratch modify only.
        change_acl(&this.pack, this.sid, true, 0x001200a9)?;
        change_acl(&this.root, this.sid, true, 0x001301bf)?;
        mark_low_integrity(&this.root)?;
        Ok(this)
    }
    /// The input directory is a host-owned sibling, never part of the writable job.
    /// Only the selected file objects receive a temporary read-only grant.
    pub(super) fn new_with_input(
        root: &Path,
        binary: &Path,
        input: &Path,
        files: &[PathBuf],
    ) -> Result<Self, Error> {
        let mut this = Self::new(root, binary)?;
        let input = input.canonicalize()?;
        if input.starts_with(&this.root)
            || this.root.starts_with(&input)
            || input.starts_with(&this.pack)
            || this.pack.starts_with(&input)
            || files.is_empty()
            || files.len() > 4096
        {
            return Err(Error::Invalid);
        }
        this.read_dir = Some(input.clone());
        change_acl_exact(&input, this.sid, true, true)?;
        for file in files {
            let file = file.canonicalize()?;
            let m = fs::symlink_metadata(&file)?;
            if file.parent() != Some(input.as_path())
                || !m.is_file()
                || m.file_attributes() & 0x400 != 0
            {
                return Err(Error::Invalid);
            }
            this.read_files.push(file.clone());
            // shortcut: a hard link shares the original's DACL, so this read grant lands on the
            // user's photo and is revoked only in Drop; a crash leaves an ACE for this run's dead
            // SID. Upgrade to a journal swept at the next start before enabling this by default.
            change_acl_exact(&file, this.sid, true, false)?;
        }
        Ok(this)
    }
    pub(super) fn capabilities(&self) -> SECURITY_CAPABILITIES {
        SECURITY_CAPABILITIES {
            AppContainerSid: self.sid,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        }
    }
    pub(super) fn verify_process(&self, process: HANDLE) -> Result<(), Error> {
        let mut token = null_mut();
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(win_error());
        }
        let mut value = 0u32;
        let mut needed = 0;
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenIsAppContainer,
                (&mut value as *mut u32).cast(),
                4,
                &mut needed,
            )
        };
        unsafe { CloseHandle(token) };
        if ok == 0 || value != 1 {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}
impl Drop for Container {
    fn drop(&mut self) {
        for p in &self.read_files {
            if let Err(e) = change_acl_exact(p, self.sid, false, false) {
                eprintln!("photo input ACL cleanup: {e:?}");
            }
        }
        if let Some(p) = &self.read_dir {
            if let Err(e) = change_acl_exact(p, self.sid, false, true) {
                eprintln!("photo input directory ACL cleanup: {e:?}");
            }
        }
        let _ = change_acl(&self.root, self.sid, false, 0);
        let _ = change_acl(&self.pack, self.sid, false, 0);
        unsafe {
            DeleteAppContainerProfile(self.profile.as_ptr());
            FreeSid(self.sid);
        }
    }
}
