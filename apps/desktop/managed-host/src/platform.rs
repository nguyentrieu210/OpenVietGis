//! Windows-native, current-user protection and same-logon restart authority.
//! No plaintext key files, renderer-selected paths or wall-derived boot IDs.
//! The volatile registry epoch is lost when the user hive is unloaded. A changed
//! logon, missing epoch or generation, rollback, and any OS error fail closed.
//! DPAPI and registry ACLs protect against other OS users, not hostile code
//! already executing as this Windows user. Neither API is a renderer contract.
use crate::{Error, HostClock, R};
use ovg_managed_mobile::lease::Clock;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use zeroize::Zeroizing;

const PLAIN_LIMIT: usize = 16 * 1024 * 1024;
const SEALED_LIMIT: usize = PLAIN_LIMIT + 64 * 1024;

/// OS known-folder location; no environment or renderer path selection.
pub fn managed_root() -> R<PathBuf> {
    imp::managed_root()
}
/// Same-directory native replacement after the caller has synced the file.
/// Caller must reject reparse points in the complete trusted path.
pub fn atomic_replace(temp: &Path, destination: &Path) -> R<()> {
    imp::atomic_replace(temp, destination)
}
/// The sidecar accepts only inherited pipe handles for its protocol streams.
pub fn verify_pipes() -> R<()> {
    imp::verify_pipes()
}
/// Close the inherited stdin/stdout pipe handles once the protocol has ended, so the parent sees EOF while the
/// process finishes bounded cleanup. Neither stream may be used afterwards.
pub fn release_pipes() {
    imp::release_pipes()
}

/// Encrypt with current-user DPAPI and an authenticated native binding.
/// The caller's manifest must include its complete scope and generation.
pub fn protect(binding: &[u8], plain: &[u8]) -> R<Zeroizing<Vec<u8>>> {
    if binding.is_empty() || binding.len() > 8192 || plain.is_empty() || plain.len() > PLAIN_LIMIT {
        return Err(Error::Invalid);
    }
    imp::crypt(binding, plain, true)
}
/// Decrypt only with the identical native binding. Returned bytes zeroize.
pub fn unprotect(binding: &[u8], sealed: &[u8]) -> R<Zeroizing<Vec<u8>>> {
    if binding.is_empty()
        || binding.len() > 8192
        || sealed.is_empty()
        || sealed.len() > SEALED_LIMIT
    {
        return Err(Error::Invalid);
    }
    imp::crypt(binding, sealed, false)
}

/// Windows uptime includes suspend/hibernation. The epoch is a random OS-held
/// volatile value tied to the process token's logon session, never wall time.
#[derive(Clone)]
pub struct OsClock(imp::ClockState);
impl OsClock {
    pub fn new() -> R<Self> {
        imp::ClockState::new().map(Self)
    }
}
impl HostClock for OsClock {
    fn now(&self) -> R<Clock> {
        self.0.now()
    }
}

/// One active native owner per generation. Clones share ownership in one
/// thread; the OS mutex cannot be transferred across threads. Drop preserves
/// the generation for restart; invalidate permanently denies this generation.
#[derive(Clone)]
pub struct OsGeneration(imp::Generation);
impl OsGeneration {
    pub fn create(id: Uuid) -> R<Self> {
        imp::Generation::create(id).map(Self)
    }
    pub fn open(slot: Uuid, generation: Uuid) -> R<Self> {
        imp::Generation::open(slot, generation).map(Self)
    }
    pub fn id(&self) -> Uuid {
        self.0.id()
    }
    pub fn generation(&self) -> Uuid {
        self.0.generation()
    }
    pub fn clock(&self) -> OsClock {
        OsClock(self.0.clock())
    }
    pub fn active(&self) -> bool {
        self.0.active()
    }
    pub fn invalidate(&self) -> R<()> {
        self.0.invalidate()
    }
    /// A new authorization rotates the token in a stable, trusted slot.
    /// SHA256 of the exact encrypted checkpoint held separately by the OS.
    pub fn checkpoint(&self) -> R<Option<[u8; 32]>> {
        self.0.checkpoint()
    }
    /// A crash between file replacement and this OS update denies resume.
    /// A stale file may never rewrite this digest during open/resume.
    pub fn replace_checkpoint(&self, expected: Option<[u8; 32]>, next: [u8; 32]) -> R<()> {
        self.0.replace_checkpoint(expected, next)
    }
    pub fn observe(&self, clock: &Clock) -> R<()> {
        self.0.observe(clock)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    #[derive(Clone)]
    pub struct ClockState;
    impl ClockState {
        pub fn new() -> R<Self> {
            Err(Error::Locked)
        }
        pub fn now(&self) -> R<Clock> {
            Err(Error::Locked)
        }
    }
    #[derive(Clone)]
    pub struct Generation;
    impl Generation {
        pub fn create(_: Uuid) -> R<Self> {
            Err(Error::Locked)
        }
        pub fn open(_: Uuid, _: Uuid) -> R<Self> {
            Err(Error::Locked)
        }
        pub fn id(&self) -> Uuid {
            Uuid::nil()
        }
        pub fn generation(&self) -> Uuid {
            Uuid::nil()
        }
        pub fn clock(&self) -> ClockState {
            ClockState
        }
        pub fn active(&self) -> bool {
            false
        }
        pub fn invalidate(&self) -> R<()> {
            Err(Error::Locked)
        }
        pub fn checkpoint(&self) -> R<Option<[u8; 32]>> {
            Err(Error::Locked)
        }
        pub fn replace_checkpoint(&self, _: Option<[u8; 32]>, _: [u8; 32]) -> R<()> {
            Err(Error::Locked)
        }
        pub fn observe(&self, _: &Clock) -> R<()> {
            Err(Error::Locked)
        }
    }
    pub fn managed_root() -> R<PathBuf> {
        Err(Error::Locked)
    }
    pub fn atomic_replace(_: &Path, _: &Path) -> R<()> {
        Err(Error::Locked)
    }
    pub fn verify_pipes() -> R<()> {
        Err(Error::Locked)
    }
    pub fn release_pipes() {}
    pub fn crypt(_: &[u8], _: &[u8], _: bool) -> R<Zeroizing<Vec<u8>>> {
        Err(Error::Locked)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        cell::Cell,
        collections::HashSet,
        ffi::{c_void, OsString},
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Component, Prefix},
        ptr::{null, null_mut},
        rc::Rc,
        sync::{Mutex, OnceLock},
    };
    use zeroize::Zeroize;

    type Handle = *mut c_void;
    type KeyHandle = *mut c_void;
    const HKCU: KeyHandle = 0x8000_0001u32 as i32 as isize as KeyHandle;
    const KEY_READ_WRITE_64: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0100;
    const REG_BINARY: u32 = 3;
    const REG_VOLATILE: u32 = 1;
    const ROOT: &str = "Software\\OpenVietGIS\\ManagedHost";
    const EPOCH_BYTES: usize = 41;
    const RECORD_BYTES: usize = 116;
    const MUTEX_WAIT_MS: u32 = 2000;
    const WAIT_OBJECT: u32 = 0;
    const WAIT_ABANDONED: u32 = 0x80;

    #[repr(C)]
    struct Guid {
        a: u32,
        b: u16,
        c: u16,
        d: [u8; 8],
    }
    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Luid {
        low: u32,
        high: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct TokenStatistics {
        token: Luid,
        authentication: Luid,
        expiration: i64,
        token_type: u32,
        impersonation: u32,
        charged: u32,
        available: u32,
        groups: u32,
        privileges: u32,
        modified: Luid,
    }

    #[link(name = "Crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "Shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(
            folder: *const Guid,
            flags: u32,
            token: Handle,
            out: *mut *mut u16,
        ) -> i32;
    }
    #[link(name = "Ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, mode: u32) -> i32;
        fn CoUninitialize();
        fn CoTaskMemFree(memory: *mut c_void);
    }
    #[link(name = "Kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, destination: *const u16, flags: u32) -> i32;
        fn GetStdHandle(kind: u32) -> Handle;
        fn GetFileType(handle: Handle) -> u32;
        fn LocalFree(memory: Handle) -> Handle;
        fn GetTickCount64() -> u64;
        fn GetCurrentProcess() -> Handle;
        fn GetCurrentThread() -> Handle;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: Handle) -> i32;
        fn CreateMutexW(security: *const c_void, owner: i32, name: *const u16) -> Handle;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn ReleaseMutex(handle: Handle) -> i32;
    }
    #[link(name = "Advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: Handle, desired: u32, token: *mut Handle) -> i32;
        fn OpenThreadToken(thread: Handle, desired: u32, as_self: i32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            class: u32,
            out: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
        fn RegCreateKeyExW(
            key: KeyHandle,
            subkey: *const u16,
            reserved: u32,
            class: *mut u16,
            options: u32,
            access: u32,
            security: *const c_void,
            result: *mut KeyHandle,
            disposition: *mut u32,
        ) -> i32;
        fn RegOpenKeyExW(
            key: KeyHandle,
            subkey: *const u16,
            options: u32,
            access: u32,
            result: *mut KeyHandle,
        ) -> i32;
        fn RegQueryValueExW(
            key: KeyHandle,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: KeyHandle,
            name: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn RegCloseKey(key: KeyHandle) -> i32;
        fn RegDeleteKeyExW(key: KeyHandle, subkey: *const u16, access: u32, reserved: u32) -> i32;
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }
    struct OsHandle(Handle);
    impl Drop for OsHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    struct RegKey(KeyHandle);
    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    impl RegKey {
        fn create(parent: KeyHandle, name: &str, volatile: bool) -> R<(Self, bool)> {
            let mut out = null_mut();
            let mut disposition = 0;
            let status = unsafe {
                RegCreateKeyExW(
                    parent,
                    wide(name).as_ptr(),
                    0,
                    null_mut(),
                    if volatile { REG_VOLATILE } else { 0 },
                    KEY_READ_WRITE_64,
                    null(),
                    &mut out,
                    &mut disposition,
                )
            };
            if status != 0 || out.is_null() {
                return Err(Error::Locked);
            }
            Ok((Self(out), disposition == 1))
        }
        fn open(parent: KeyHandle, name: &str) -> R<Self> {
            let mut out = null_mut();
            let status = unsafe {
                RegOpenKeyExW(parent, wide(name).as_ptr(), 0, KEY_READ_WRITE_64, &mut out)
            };
            if status != 0 || out.is_null() {
                return Err(Error::Locked);
            }
            Ok(Self(out))
        }
        fn read<const N: usize>(&self, name: &str) -> R<[u8; N]> {
            let mut bytes = [0; N];
            let mut size = N as u32;
            let mut kind = 0;
            let status = unsafe {
                RegQueryValueExW(
                    self.0,
                    wide(name).as_ptr(),
                    null_mut(),
                    &mut kind,
                    bytes.as_mut_ptr(),
                    &mut size,
                )
            };
            if status != 0 || kind != REG_BINARY || size as usize != N {
                return Err(Error::Locked);
            }
            Ok(bytes)
        }
        fn write(&self, name: &str, bytes: &[u8]) -> R<()> {
            let status = unsafe {
                RegSetValueExW(
                    self.0,
                    wide(name).as_ptr(),
                    0,
                    REG_BINARY,
                    bytes.as_ptr(),
                    u32::try_from(bytes.len()).map_err(|_| Error::Invalid)?,
                )
            };
            if status != 0 {
                return Err(Error::Locked);
            }
            Ok(())
        }
    }

    // The Rc marker enforces thread ownership of the Windows mutex.
    struct NativeMutex {
        handle: OsHandle,
        _thread: std::marker::PhantomData<Rc<()>>,
    }
    impl NativeMutex {
        fn acquire(name: &str, wait: u32) -> R<Self> {
            let raw = unsafe { CreateMutexW(null(), 0, wide(name).as_ptr()) };
            if raw.is_null() {
                return Err(Error::Locked);
            }
            let handle = OsHandle(raw);
            let status = unsafe { WaitForSingleObject(raw, wait) };
            if !matches!(status, WAIT_OBJECT | WAIT_ABANDONED) {
                return Err(Error::Locked);
            }
            // An abandoned owner never causes record initialization: every
            // caller must still validate the existing epoch/generation.
            Ok(Self {
                handle,
                _thread: std::marker::PhantomData,
            })
        }
    }
    impl Drop for NativeMutex {
        fn drop(&mut self) {
            unsafe {
                ReleaseMutex(self.handle.0);
            }
        }
    }

    fn native_path(path: &Path) -> R<Vec<u16>> {
        if !path.is_absolute() {
            return Err(Error::Invalid);
        }
        let mut parts = path.components();
        match parts.next() {
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => {}
            _ => return Err(Error::Invalid),
        }
        if !matches!(parts.next(), Some(Component::RootDir)) {
            return Err(Error::Invalid);
        }
        for component in parts {
            let Component::Normal(name) = component else {
                return Err(Error::Invalid);
            };
            if name.encode_wide().any(|ch| ch == 0 || ch == ':' as u16) {
                return Err(Error::Invalid);
            }
        }
        let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
        if name.is_empty() || name.len() >= 32_767 || name.contains(&0) {
            return Err(Error::Invalid);
        }
        name.push(0);
        Ok(name)
    }

    struct ComApartment(bool);
    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }
    struct ShellString(*mut u16);
    impl Drop for ShellString {
        fn drop(&mut self) {
            unsafe {
                CoTaskMemFree(self.0.cast());
            }
        }
    }
    pub fn managed_root() -> R<PathBuf> {
        // Refuse impersonation before resolving a per-user native location.
        logon()?;
        let hr = unsafe { CoInitializeEx(null_mut(), 2) };
        // RPC_E_CHANGED_MODE means the caller already initialized another
        // apartment; do not uninitialize that caller-owned apartment.
        if hr < 0 && hr as u32 != 0x8001_0106 {
            return Err(Error::Locked);
        }
        let _apartment = ComApartment(hr >= 0);
        const LOCAL_APP_DATA: Guid = Guid {
            a: 0xf1b3_2785,
            b: 0x6fba,
            c: 0x4fcf,
            d: [0x9d, 0x55, 0x7b, 0x8e, 0x7f, 0x15, 0x70, 0x91],
        };
        let mut raw = null_mut();
        let status = unsafe { SHGetKnownFolderPath(&LOCAL_APP_DATA, 0, null_mut(), &mut raw) };
        let path = ShellString(raw);
        if status < 0 || path.0.is_null() {
            return Err(Error::Locked);
        }
        let mut len = 0;
        while len < 32_767 && unsafe { *path.0.add(len) } != 0 {
            len += 1;
        }
        if len == 0 || len == 32_767 {
            return Err(Error::Locked);
        }
        let folder = OsString::from_wide(unsafe { std::slice::from_raw_parts(path.0, len) });
        let relative =
            if ovg_desktop_managed_bridge::enrollment::EnrollmentProfile::configuration_present() {
                ovg_desktop_managed_bridge::enrollment::EnrollmentProfile::configured()
                    .map_err(|_| Error::Locked)?
                    .relative_root()
            } else {
                PathBuf::from("OpenVietGIS")
                    .join("ManagedCandidate")
                    .join("v1")
            };
        let root = PathBuf::from(folder).join(relative);
        native_path(&root)?;
        Ok(root)
    }
    pub fn atomic_replace(temp: &Path, destination: &Path) -> R<()> {
        if temp == destination || temp.parent() != destination.parent() {
            return Err(Error::Invalid);
        }
        let source = native_path(temp)?;
        let target = native_path(destination)?;
        // Never COPY_ALLOWED: cross-volume copy/delete cannot meet this contract.
        if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0x1 | 0x8) } == 0 {
            return Err(Error::Locked);
        }
        Ok(())
    }
    pub fn release_pipes() {
        for stream in [-10i32, -11i32] {
            let handle = unsafe { GetStdHandle(stream as u32) };
            if !handle.is_null() && handle as isize != -1 {
                unsafe { CloseHandle(handle) };
            }
        }
    }
    pub fn verify_pipes() -> R<()> {
        for stream in [-10i32, -11i32] {
            let handle = unsafe { GetStdHandle(stream as u32) };
            if handle.is_null() || handle as isize == -1 || unsafe { GetFileType(handle) } != 3 {
                return Err(Error::Locked);
            }
        }
        Ok(())
    }

    fn logon() -> R<String> {
        let mut thread_token = null_mut();
        if unsafe { OpenThreadToken(GetCurrentThread(), 8, 1, &mut thread_token) } != 0 {
            drop(OsHandle(thread_token));
            return Err(Error::Locked); // No impersonation identity ambiguity.
        }
        if unsafe { GetLastError() } != 1008 {
            return Err(Error::Locked);
        }
        let mut token = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), 8, &mut token) } == 0 || token.is_null() {
            return Err(Error::Locked);
        }
        let token = OsHandle(token);
        let mut statistics = TokenStatistics::default();
        let mut returned = 0;
        let size = std::mem::size_of::<TokenStatistics>() as u32;
        if unsafe {
            GetTokenInformation(
                token.0,
                10,
                (&mut statistics as *mut TokenStatistics).cast(),
                size,
                &mut returned,
            )
        } == 0
            || returned != size
            || statistics.token_type != 1
        {
            return Err(Error::Locked);
        }
        let id = &statistics.authentication;
        if id.low == 0 && id.high == 0 {
            return Err(Error::Locked);
        }
        Ok(format!("{:08x}{:08x}", id.high as u32, id.low))
    }

    struct Epoch {
        key: RegKey,
        logon: String,
        nonce: Uuid,
        identity: String,
        locked: Cell<bool>,
    }
    #[derive(Clone)]
    pub struct ClockState(Rc<Epoch>);
    impl ClockState {
        pub fn new() -> R<Self> {
            let logon = logon()?;
            let name = format!("Local\\OpenVietGIS.Managed.Epoch.{logon}");
            let _guard = NativeMutex::acquire(&name, MUTEX_WAIT_MS)?;
            let (root, _) = RegKey::create(HKCU, ROOT, false)?;
            let (key, fresh) = RegKey::create(root.0, &format!("VolatileV1\\{logon}"), true)?;
            let now = unsafe { GetTickCount64() };
            let wall = crate::clock::wall()?;
            if fresh {
                let mut record = [0; EPOCH_BYTES];
                record[0] = 1;
                record[1..17].copy_from_slice(Uuid::new_v4().as_bytes());
                record[17..25].copy_from_slice(&now.to_le_bytes());
                record[25..33].copy_from_slice(&wall.to_le_bytes());
                record[33..41].copy_from_slice(&now.to_le_bytes());
                key.write("epoch", &record)?;
            }
            let bytes = key.read::<EPOCH_BYTES>("epoch")?;
            let nonce = Uuid::from_slice(&bytes[1..17]).map_err(|_| Error::Locked)?;
            let created = u64::from_le_bytes(bytes[17..25].try_into().unwrap());
            let last_wall = i64::from_le_bytes(bytes[25..33].try_into().unwrap());
            let last_tick = u64::from_le_bytes(bytes[33..41].try_into().unwrap());
            if bytes[0] != 1
                || nonce.is_nil()
                || now < created
                || now < last_tick
                || wall < last_wall
            {
                return Err(Error::Locked);
            }
            let identity = format!("windows-logon-v1:{logon}:{nonce}");
            Ok(Self(Rc::new(Epoch {
                key,
                logon,
                nonce,
                identity,
                locked: Cell::new(false),
            })))
        }
        fn checked_now(&self) -> R<Clock> {
            if self.0.locked.get() || logon()? != self.0.logon {
                return Err(Error::Locked);
            }
            let _guard = NativeMutex::acquire(
                &format!("Local\\OpenVietGIS.Managed.Epoch.{}", self.0.logon),
                MUTEX_WAIT_MS,
            )?;
            let mut bytes = self.0.key.read::<EPOCH_BYTES>("epoch")?;
            let tick = unsafe { GetTickCount64() };
            let wall = crate::clock::wall()?;
            let nonce = Uuid::from_slice(&bytes[1..17]).map_err(|_| Error::Locked)?;
            let created = u64::from_le_bytes(bytes[17..25].try_into().unwrap());
            let last_wall = i64::from_le_bytes(bytes[25..33].try_into().unwrap());
            let last_tick = u64::from_le_bytes(bytes[33..41].try_into().unwrap());
            if bytes[0] != 1
                || nonce != self.0.nonce
                || tick < created
                || tick < last_tick
                || wall < last_wall
            {
                return Err(Error::Locked);
            }
            bytes[25..33].copy_from_slice(&wall.to_le_bytes());
            bytes[33..41].copy_from_slice(&tick.to_le_bytes());
            self.0.key.write("epoch", &bytes)?;
            Ok(Clock {
                boot_id: self.0.identity.clone(),
                monotonic_ms: tick,
                wall_ms: wall,
            })
        }
        pub fn now(&self) -> R<Clock> {
            let result = self.checked_now();
            if result.is_err() {
                self.0.locked.set(true);
            }
            result
        }
    }

    static OWNERS: OnceLock<Mutex<HashSet<Uuid>>> = OnceLock::new();
    struct Owner {
        id: Uuid,
        generation: Uuid,
        clock: ClockState,
        key: RegKey,
        active: Cell<bool>,
        _mutex: NativeMutex,
    }
    impl Drop for Owner {
        fn drop(&mut self) {
            if let Ok(mut owners) = OWNERS.get_or_init(Mutex::default).lock() {
                owners.remove(&self.id);
            }
        }
    }
    #[derive(Clone)]
    pub struct Generation(Rc<Owner>);
    struct Record {
        active: bool,
        digest: Option<[u8; 32]>,
        wall: i64,
        tick: u64,
    }
    impl Generation {
        fn load(id: Uuid, expected: Option<Uuid>) -> R<Self> {
            if id.is_nil() || expected.is_some_and(|id| id.is_nil()) {
                return Err(Error::Invalid);
            }
            let create = expected.is_none();
            let generation = expected.unwrap_or_else(Uuid::new_v4);
            let clock = ClockState::new()?;
            let now = clock.now()?;
            let guard = NativeMutex::acquire(
                &format!(
                    "Local\\OpenVietGIS.Managed.Generation.{}.{}",
                    clock.0.logon, id
                ),
                0,
            )?;
            let mut owners = OWNERS
                .get_or_init(Mutex::default)
                .lock()
                .map_err(|_| Error::Locked)?;
            if owners.contains(&id) {
                return Err(Error::Locked);
            }
            let name = format!("s-{id}");
            let key = if create {
                // Explicit fresh authorization rotates the stable slot. Resume
                // never enters this branch or recreates a missing OS record.
                RegKey::create(clock.0.key.0, &name, true)?.0
            } else {
                RegKey::open(clock.0.key.0, &name)?
            };
            if create {
                let record = Self::encode(
                    id,
                    generation,
                    &clock,
                    &Record {
                        active: true,
                        digest: None,
                        wall: now.wall_ms,
                        tick: now.monotonic_ms,
                    },
                );
                key.write("record", &record)?;
            }
            owners.insert(id);
            drop(owners);
            let value = Self(Rc::new(Owner {
                id,
                generation,
                clock,
                key,
                active: Cell::new(true),
                _mutex: guard,
            }));
            let record = value.read()?;
            if !record.active
                || (!create && record.digest.is_none())
                || now.wall_ms < record.wall
                || now.monotonic_ms < record.tick
            {
                return Err(Error::Locked);
            }
            Ok(value)
        }
        pub fn create(id: Uuid) -> R<Self> {
            Self::load(id, None)
        }
        pub fn open(id: Uuid, generation: Uuid) -> R<Self> {
            Self::load(id, Some(generation))
        }
        pub fn id(&self) -> Uuid {
            self.0.id
        }
        pub fn generation(&self) -> Uuid {
            self.0.generation
        }
        pub fn clock(&self) -> ClockState {
            self.0.clock.clone()
        }
        fn encode(
            id: Uuid,
            generation: Uuid,
            clock: &ClockState,
            record: &Record,
        ) -> [u8; RECORD_BYTES] {
            let mut out = [0; RECORD_BYTES];
            out[0] = 1;
            out[1] = u8::from(record.active);
            out[2] = u8::from(record.digest.is_some());
            out[4..20].copy_from_slice(id.as_bytes());
            out[100..116].copy_from_slice(generation.as_bytes());
            out[20..52].copy_from_slice(&Sha256::digest(clock.0.identity.as_bytes()));
            out[52..60].copy_from_slice(&record.wall.to_le_bytes());
            out[60..68].copy_from_slice(&record.tick.to_le_bytes());
            if let Some(digest) = record.digest {
                out[68..100].copy_from_slice(&digest);
            }
            out
        }
        fn read(&self) -> R<Record> {
            let bytes = self.0.key.read::<RECORD_BYTES>("record")?;
            let epoch: [u8; 32] = Sha256::digest(self.0.clock.0.identity.as_bytes()).into();
            if bytes[0] != 1
                || bytes[1] > 1
                || bytes[2] > 1
                || bytes[3] != 0
                || &bytes[4..20] != self.0.id.as_bytes()
                || bytes[20..52] != epoch
                || &bytes[100..116] != self.0.generation.as_bytes()
            {
                return Err(Error::Locked);
            }
            let wall = i64::from_le_bytes(bytes[52..60].try_into().unwrap());
            if wall <= 0 {
                return Err(Error::Locked);
            }
            Ok(Record {
                active: bytes[1] == 1,
                digest: if bytes[2] == 1 {
                    Some(bytes[68..100].try_into().unwrap())
                } else {
                    None
                },
                wall,
                tick: u64::from_le_bytes(bytes[60..68].try_into().unwrap()),
            })
        }
        fn checked(&self) -> R<Record> {
            if !self.0.active.get() {
                return Err(Error::Locked);
            }
            let result = (|| {
                let record = self.read()?;
                let now = self.0.clock.now()?;
                if !record.active || now.wall_ms < record.wall || now.monotonic_ms < record.tick {
                    return Err(Error::Locked);
                }
                Ok(record)
            })();
            if result.is_err() {
                // A later process must also deny authority after a known clock
                // rollback or OS-record failure; do not merely lock this view.
                let _ = self.invalidate();
            }
            result
        }
        fn write(&self, record: &Record) -> R<()> {
            let result = self.0.key.write(
                "record",
                &Self::encode(self.0.id, self.0.generation, &self.0.clock, record),
            );
            if result.is_err() {
                self.0.active.set(false);
            }
            result
        }
        pub fn active(&self) -> bool {
            self.checked().is_ok()
        }
        pub fn invalidate(&self) -> R<()> {
            self.0.active.set(false);
            let result = (|| {
                let mut record = self.read()?;
                record.active = false;
                self.write(&record)
            })();
            if result.is_err() {
                // A missing/deleted OS record also denies every later open.
                let status = unsafe {
                    RegDeleteKeyExW(
                        self.0.clock.0.key.0,
                        wide(&format!("s-{}", self.0.id)).as_ptr(),
                        0x0100,
                        0,
                    )
                };
                if status == 0 || status == 2 {
                    return Ok(());
                }
            }
            result
        }
        pub fn checkpoint(&self) -> R<Option<[u8; 32]>> {
            self.checked().map(|r| r.digest)
        }
        pub fn replace_checkpoint(&self, expected: Option<[u8; 32]>, next: [u8; 32]) -> R<()> {
            let mut record = self.checked()?;
            if record.digest != expected {
                return Err(Error::Locked);
            }
            record.digest = Some(next);
            self.write(&record)
        }
        pub fn observe(&self, observed: &Clock) -> R<()> {
            let mut record = self.checked()?;
            let current = self.0.clock.now()?;
            if observed.boot_id != current.boot_id
                || observed.wall_ms < record.wall
                || observed.monotonic_ms < record.tick
                || observed.wall_ms > current.wall_ms
                || observed.monotonic_ms > current.monotonic_ms
            {
                let _ = self.invalidate();
                return Err(Error::Locked);
            }
            record.wall = observed.wall_ms;
            record.tick = observed.monotonic_ms;
            self.write(&record)
        }
    }

    struct ProtectedOutput(Blob);
    impl Drop for ProtectedOutput {
        fn drop(&mut self) {
            if !self.0.data.is_null() {
                // DPAPI owns this allocation; wipe plaintext before LocalFree.
                if self.0.len as usize <= SEALED_LIMIT {
                    unsafe { std::slice::from_raw_parts_mut(self.0.data, self.0.len as usize) }
                        .zeroize();
                }
                unsafe {
                    LocalFree(self.0.data.cast());
                }
            }
        }
    }
    pub fn crypt(binding: &[u8], bytes: &[u8], encrypt: bool) -> R<Zeroizing<Vec<u8>>> {
        // Hash public scope/generation binding with a fixed protocol domain.
        let mut hasher = Sha256::new();
        hasher.update(b"openvietgis-desktop-dpapi-v1\0");
        hasher.update((binding.len() as u64).to_be_bytes());
        hasher.update(binding);
        let entropy = hasher.finalize();
        let input = Blob {
            len: bytes.len() as u32,
            data: bytes.as_ptr() as *mut u8,
        };
        let entropy = Blob {
            len: entropy.len() as u32,
            data: entropy.as_ptr() as *mut u8,
        };
        let mut output = ProtectedOutput(Blob {
            len: 0,
            data: null_mut(),
        });
        let ok = unsafe {
            if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    &entropy,
                    null_mut(),
                    null_mut(),
                    1,
                    &mut output.0,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    &entropy,
                    null_mut(),
                    null_mut(),
                    1,
                    &mut output.0,
                )
            }
        };
        let bound = if encrypt { SEALED_LIMIT } else { PLAIN_LIMIT };
        if ok == 0 || output.0.data.is_null() || output.0.len == 0 || output.0.len as usize > bound
        {
            return Err(Error::Locked);
        }
        Ok(Zeroizing::new(
            unsafe { std::slice::from_raw_parts(output.0.data, output.0.len as usize) }.to_vec(),
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        process::{Command, Stdio},
    };

    #[test]
    fn windows_known_folder_and_same_directory_replace() {
        let root = managed_root().unwrap();
        assert!(root.is_absolute());
        assert!(root.ends_with(Path::new("OpenVietGIS").join("ManagedCandidate").join("v1")));
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("checkpoint.next");
        let dest = dir.path().join("checkpoint.sealed");
        fs::write(&dest, b"old-protected-fixture").unwrap();
        fs::write(&temp, b"new-protected-fixture").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&temp)
            .unwrap()
            .sync_all()
            .unwrap();
        atomic_replace(&temp, &dest).unwrap();
        assert!(!temp.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"new-protected-fixture");
        assert!(atomic_replace(&temp, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"new-protected-fixture");
        assert_eq!(
            atomic_replace(Path::new("relative.next"), &dest),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn windows_dpapi_binding_integrity_and_current_user_roundtrip() {
        let secret = Zeroizing::new(b"synthetic-key-never-written-in-plaintext".to_vec());
        let sealed = protect(b"scope-a/generation-a", &secret).unwrap();
        assert!(!sealed.windows(secret.len()).any(|w| w == secret.as_slice()));
        assert_eq!(
            &*unprotect(b"scope-a/generation-a", &sealed).unwrap(),
            &*secret
        );
        assert!(unprotect(b"scope-b/generation-a", &sealed).is_err());
        let mut damaged = sealed.clone();
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0x80;
        assert!(unprotect(b"scope-a/generation-a", &damaged).is_err());
        assert_eq!(protect(b"", b"x").err(), Some(Error::Invalid));
        assert_eq!(unprotect(b"context", &[]).err(), Some(Error::Invalid));
    }

    #[test]
    fn windows_generation_survives_owner_drop_but_never_revocation_or_recreate() {
        let id = Uuid::new_v4();
        assert!(OsGeneration::open(id, Uuid::new_v4()).is_err());
        let generation = OsGeneration::create(id).unwrap();
        let token = generation.generation();
        let clock = generation.clock();
        let before = clock.now().unwrap();
        assert!(OsGeneration::open(id, token).is_err());
        assert!(OsGeneration::create(id).is_err());
        assert_eq!(generation.checkpoint().unwrap(), None);
        generation.replace_checkpoint(None, [7; 32]).unwrap();
        generation.observe(&before).unwrap();
        drop(generation);
        let reopened = OsGeneration::open(id, token).unwrap();
        let now = reopened.clock().now().unwrap();
        assert_eq!(before.boot_id, now.boot_id);
        assert!(now.monotonic_ms >= before.monotonic_ms);
        assert_eq!(reopened.checkpoint().unwrap(), Some([7; 32]));
        assert!(reopened.replace_checkpoint(None, [8; 32]).is_err());
        reopened.replace_checkpoint(Some([7; 32]), [8; 32]).unwrap();
        reopened.invalidate().unwrap();
        assert!(!reopened.active());
        drop(reopened);
        assert!(OsGeneration::open(id, token).is_err());
        let rotated = OsGeneration::create(id).unwrap();
        let new_token = rotated.generation();
        assert_ne!(new_token, token);
        rotated.replace_checkpoint(None, [10; 32]).unwrap();
        drop(rotated);
        assert!(OsGeneration::open(id, token).is_err());
        OsGeneration::open(id, new_token)
            .unwrap()
            .invalidate()
            .unwrap();
    }

    #[test]
    fn windows_os_state_and_dpapi_cross_process_restart() {
        let id = Uuid::new_v4();
        let generation = OsGeneration::create(id).unwrap();
        let token = generation.generation();
        let clock = generation.clock().now().unwrap();
        let sealed = protect(id.as_bytes(), b"synthetic-child-key").unwrap();
        let digest: [u8; 32] = Sha256::digest(&*sealed).into();
        generation.replace_checkpoint(None, digest).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("protected.json");
        fs::write(
            &input,
            serde_json::to_vec(&serde_json::json!({
                "id": id, "generation": token, "boot": clock.boot_id, "tick": clock.monotonic_ms,
                "sealed": STANDARD.encode(&*sealed), "digest": STANDARD.encode(digest),
            }))
            .unwrap(),
        )
        .unwrap();
        // The next native process opens after the previous owner is gone.
        drop(generation);
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::tests::windows_restart_child",
                "--ignored",
                "--nocapture",
            ])
            .env("OVG_PLATFORM_RESTART_TEST", &input)
            .stdin(Stdio::piped())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child process failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("WINDOWS_RESTART_CHILD_OK"));
        // Child revoked the OS generation. The unchanged encrypted file cannot reopen.
        assert!(OsGeneration::open(id, token).is_err());
    }

    #[test]
    #[ignore = "launched by windows_os_state_and_dpapi_cross_process_restart"]
    fn windows_restart_child() {
        verify_pipes().unwrap();
        let input = std::env::var_os("OVG_PLATFORM_RESTART_TEST").expect("private test fixture");
        let v: serde_json::Value = serde_json::from_slice(&fs::read(input).unwrap()).unwrap();
        let id: Uuid = serde_json::from_value(v["id"].clone()).unwrap();
        let token: Uuid = serde_json::from_value(v["generation"].clone()).unwrap();
        let sealed = STANDARD.decode(v["sealed"].as_str().unwrap()).unwrap();
        let generation = OsGeneration::open(id, token).unwrap();
        let clock = generation.clock().now().unwrap();
        assert_eq!(clock.boot_id, v["boot"].as_str().unwrap());
        assert!(clock.monotonic_ms >= v["tick"].as_u64().unwrap());
        let digest: [u8; 32] = Sha256::digest(&sealed).into();
        assert_eq!(generation.checkpoint().unwrap(), Some(digest));
        assert_eq!(
            &*unprotect(id.as_bytes(), &sealed).unwrap(),
            b"synthetic-child-key"
        );
        generation
            .replace_checkpoint(Some(digest), [9; 32])
            .unwrap();
        assert_ne!(generation.checkpoint().unwrap(), Some(digest));
        generation.invalidate().unwrap();
        println!("WINDOWS_RESTART_CHILD_OK");
    }
}
