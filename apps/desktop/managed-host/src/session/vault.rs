//! Windows same-logon/same-boot recovery of a previously authorized workspace.
//! The native launcher enrolls a fixed scope and trust key. The renderer has no
//! path, enrollment, trust, credential, key or clock setter. Reboot/logoff, an OS
//! record loss, a stale disk backup, or a known denial require fresh authority.
use super::*;
use crate::{
    authority::DurableAuthority,
    ipc::{self, BoundWorkspace, Handler},
    platform::{self, OsClock, OsGeneration},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, PathBuf},
    rc::Rc,
};

const MAGIC: &[u8; 8] = b"OVGDSK01";
const MAX_SEALED: usize = 16 * 1024 * 1024 + 64 * 1024;
const STATE: &str = "authority.bin";
const DATABASE: &str = "workspace.db";
const REPARSE: u32 = 0x400;
const OPEN_REPARSE: u32 = 0x00200000;
const BACKUP_SEMANTICS: u32 = 0x02000000;

/// Created by trusted native enrollment, never deserialized from renderer IPC.
#[derive(Clone)]
pub struct Vault {
    root: PathBuf,
    slot: Uuid,
    scope: Scope,
    layers: BTreeSet<Uuid>,
    trust: ServerTrust,
}
impl Vault {
    pub fn new(
        root: PathBuf,
        slot: Uuid,
        scope: Scope,
        layers: &[Uuid],
        trust: ServerTrust,
    ) -> R<Self> {
        scope.validate()?;
        let set: BTreeSet<_> = layers.iter().copied().collect();
        if !root.is_absolute()
            || slot.is_nil()
            || trust.origin != scope.origin
            || scope.issuer != scope.origin
            || !(1..=8).contains(&set.len())
            || set.len() != layers.len()
            || set.contains(&Uuid::nil())
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            root,
            slot,
            scope,
            layers: set,
            trust,
        })
    }
    /// Fixed application storage location, selected only by the native parent.
    pub fn registered(slot: Uuid, scope: Scope, layers: &[Uuid], trust: ServerTrust) -> R<Self> {
        Self::new(
            platform::managed_root()?.join(slot.to_string()),
            slot,
            scope,
            layers,
            trust,
        )
    }

    /// Install only after real native exchange and challenge-verified bootstrap.
    /// A new generation atomically supersedes old copies at the OS slot. An old
    /// DB key may be reused only for exactly the same authenticated managed scope.
    pub fn install(
        &self,
        mut session: NativeSession,
        mut package: VerifiedPackage,
    ) -> R<Workspace> {
        let directory = directory(&self.root, true)?;
        let clock = OsClock::new()?;
        let now = clock.now()?;
        self.check_package(&package, &now)?;
        if session.scope(self.scope.organization, self.scope.project)? != self.scope {
            return Err(Error::Locked);
        }
        session.remaining()?;
        let path = self.root.join(DATABASE);
        check_database(&path, true)?;
        let key = match read_file(&self.root.join(STATE)) {
            Ok(bytes) => {
                // This is a key escrow read under NEW verified authority; it does
                // not make an old generation, old lease or old token usable.
                let (_, mut previous) = decode(self.slot, &bytes)?;
                if previous.scope != self.scope
                    || previous.slot != self.slot
                    || previous.layers.iter().copied().collect::<BTreeSet<_>>() != self.layers
                    || previous.key_id != self.trust.key_id
                    || previous.public_key != STANDARD.encode(self.trust.key.as_bytes())
                {
                    return Err(Error::Locked);
                }
                decode_key(&mut previous.database_key)?
            }
            Err(Error::Storage) if !self.root.join(STATE).exists() && !path.exists() => {
                let mut material = Zeroizing::new(Vec::with_capacity(32));
                material.extend_from_slice(Uuid::new_v4().as_bytes());
                material.extend_from_slice(Uuid::new_v4().as_bytes());
                Zeroizing::new(Sha256::digest(&*material).into())
            }
            Err(error) => return Err(error),
        };
        let generation = OsGeneration::create(self.slot)?;
        let mut pending = PendingGeneration {
            generation: generation.clone(),
            committed: false,
        };
        let guard = Authority::durable(Rc::new(GenerationGuard(generation.clone())));
        session.authority.invalidate_checked()?;
        package.authority.invalidate_checked()?;
        session.authority = guard.clone();
        package.authority = guard;
        let record = Record::capture(self, &mut session, &package, &key, &generation, &clock)?;
        let bytes = encode(&record)?;
        publish(&self.root, &bytes, &generation)?;
        // Persist the encrypted recovery record before touching the database.
        // A crash during installation leaves either a complete store or a locked
        // non-ready one, and never loses the only OS-wrapped key.
        let guarded = GuardedClock::new(generation.clone());
        let mut coordinator = package.open(&path, key, &mut session, guarded)?;
        coordinator.install_signed_snapshot(package.snapshot()?)?;
        coordinator.edit_allowed()?;
        pending.committed = true;
        Ok(Workspace {
            vault: self.clone(),
            coordinator,
            session,
            generation,
            directory,
            layers: self.layers.iter().copied().collect(),
            request_edit: package.lease()?.claims().can_edit,
        })
    }

    /// Fresh login may change native session and device, but never the human
    /// principal, project, signer, layers, source set, or permission epoch.
    /// Publish recoverable escrow before the atomic SQLCipher migration.
    pub fn recover_login(
        &self,
        mut session: NativeSession,
        mut package: VerifiedPackage,
    ) -> R<Workspace> {
        use ovg_managed_mobile::store::{same_recovery_owner, Store};
        let directory = directory(&self.root, false)?;
        let clock = OsClock::new()?;
        let now = clock.now()?;
        self.check_package(&package, &now)?;
        if session.scope(self.scope.organization, self.scope.project)? != self.scope {
            return Err(Error::Locked);
        }
        session.remaining()?;
        let path = self.root.join(DATABASE);
        check_database(&path, false)?;
        let old_record = read_file(&self.root.join(STATE))?;
        let (_, mut previous) = decode(self.slot, &old_record)?;
        if !same_recovery_owner(&previous.scope, &self.scope)
            || previous.layers.iter().copied().collect::<BTreeSet<_>>() != self.layers
            || previous.key_id != self.trust.key_id
            || previous.public_key != STANDARD.encode(self.trust.key.as_bytes())
        {
            return Err(Error::Locked);
        }
        // The old signature is checked for identity, scope and snapshot source
        // provenance only. Its expired lease is NEVER used to open a view.
        let old_package =
            previous
                .package
                .restore(&previous.scope, &self.trust, Authority::default())?;
        if old_package.epoch != package.epoch
            || old_package.lease()?.claims().can_edit != package.lease()?.claims().can_edit
        {
            return Err(Error::Locked);
        }
        snapshot_layers(old_package.snapshot()?, &self.layers)?;
        let key = decode_key(&mut previous.database_key)?;
        // Obtain the OS slot exclusively BEFORE opening the old SQLCipher
        // database. A different account was rejected before this step.
        let generation = OsGeneration::create(self.slot)?;
        let mut pending = PendingGeneration {
            generation: generation.clone(),
            committed: false,
        };
        if *read_file(&self.root.join(STATE))? != *old_record {
            return Err(Error::Locked);
        }
        // If an earlier publication was interrupted, only the authenticated
        // old/new scopes from that sealed record may identify the actual DB.
        let old_scope = Store::recovery_database_scope(
            &path,
            &key,
            &previous.scope,
            previous.migration_from.as_ref(),
        )?;
        if !same_recovery_owner(&old_scope, &self.scope) || old_scope.session == self.scope.session
        {
            return Err(Error::Locked);
        }
        Store::check_recovery(
            &path,
            &key,
            &old_scope,
            &self.scope,
            &package.lease()?,
            &now,
            package.snapshot()?,
        )?;
        let guard = Authority::durable(Rc::new(GenerationGuard(generation.clone())));
        session.authority.invalidate_checked()?;
        package.authority.invalidate_checked()?;
        session.authority = guard.clone();
        package.authority = guard;
        let mut record = Record::capture(self, &mut session, &package, &key, &generation, &clock)?;
        record.migration_from = Some(old_scope.clone());
        publish(&self.root, &encode(&record)?, &generation)?;
        let guarded = GuardedClock::new(generation.clone());
        Store::recover_session(
            &path,
            key.clone(),
            &old_scope,
            &self.scope,
            &package.lease()?,
            &guarded.now()?,
            package.snapshot()?,
        )?;
        let mut coordinator = package.open(&path, key, &mut session, guarded)?;
        coordinator.edit_allowed()?;
        pending.committed = true;
        Ok(Workspace {
            vault: self.clone(),
            coordinator,
            session,
            generation,
            directory,
            layers: self.layers.iter().copied().collect(),
            request_edit: package.lease()?.claims().can_edit,
        })
    }

    /// Resume uses the existing OS marker; it never creates/repairs one from disk.
    pub fn resume(&self) -> R<Workspace> {
        let directory = directory(&self.root, false)?;
        let (generation, record) = load(&self.root, self.slot)?;
        if record.scope != self.scope
            || record.layers.iter().copied().collect::<BTreeSet<_>>() != self.layers
            || record.key_id != self.trust.key_id
            || record.public_key != STANDARD.encode(self.trust.key.as_bytes())
        {
            let _ = generation.invalidate();
            return Err(Error::Locked);
        }
        self.restore(record, generation, directory)
    }

    fn check_package(&self, package: &VerifiedPackage, now: &Clock) -> R<()> {
        if !package.authority.active()
            || package.scope != self.scope
            || package.key != self.trust.key
            || package.key_id != self.trust.key_id
        {
            return Err(Error::Locked);
        }
        let lease = package.lease()?;
        lease.check(
            now,
            &self.scope,
            package.epoch,
            ovg_managed_mobile::lease::Action::Read,
        )?;
        if lease.claims().issued_ms != package.server_ms
            || lease
                .claims()
                .expires_ms
                .checked_sub(lease.claims().issued_ms)
                .is_none_or(|v| !(1..=300_000).contains(&v))
        {
            return Err(Error::Locked);
        }
        snapshot_layers(&package.snapshot, &self.layers)?;
        Ok(())
    }

    fn restore(
        &self,
        mut record: Record,
        generation: OsGeneration,
        directory: File,
    ) -> R<Workspace> {
        let restored = (|| {
            if record.version != 1
                || record.slot != self.slot
                || record.generation != generation.generation()
                || record.scope != self.scope
                || record.layers.len() != self.layers.len()
            {
                return Err(Error::Locked);
            }
            let clock = GuardedClock::new(generation.clone());
            let now = clock.now()?;
            let authority = Authority::durable(Rc::new(GenerationGuard(generation.clone())));
            let mut session = record
                .credentials
                .restore(&self.scope, &now, authority.clone())?;
            let package = record
                .package
                .restore(&self.scope, &self.trust, authority)?;
            self.check_package(&package, &now)?;
            let key = decode_key(&mut record.database_key)?;
            let path = self.root.join(DATABASE);
            check_database(&path, false)?;
            if let Some(previous) = record.migration_from.as_ref() {
                ovg_managed_mobile::store::Store::recover_session(
                    &path,
                    key.clone(),
                    previous,
                    &self.scope,
                    &package.lease()?,
                    &now,
                    package.snapshot()?,
                )?;
            }
            let mut coordinator = package.open(&path, key, &mut session, clock)?;
            // Existing store only: never reinstall a stale bootstrap on resume.
            for layer in &self.layers {
                coordinator.layer_pins(*layer)?;
            }
            Ok(Workspace {
                vault: self.clone(),
                coordinator,
                session,
                generation: generation.clone(),
                directory,
                layers: self.layers.iter().copied().collect(),
                request_edit: package.lease()?.claims().can_edit,
            })
        })();
        if restored.is_err() {
            let _ = generation.invalidate();
        }
        restored
    }

    /// The caller already performed a read-only permission check. After
    /// entering this method, any uncertain rotation locks the connection;
    /// no caller may retry the consumed token or recover the old authority.
    fn rotate_prechecked(&self, workspace: Workspace) -> R<Workspace> {
        let Workspace {
            vault,
            coordinator,
            mut session,
            generation,
            directory,
            layers,
            request_edit,
        } = workspace;
        if vault.root != self.root
            || vault.slot != self.slot
            || vault.scope != self.scope
            || session.scope(self.scope.organization, self.scope.project)? != self.scope
            || layers.iter().copied().collect::<BTreeSet<_>>() != self.layers
            || !generation.active()
        {
            let _ = generation.invalidate();
            return Err(Error::Locked);
        }
        // Never use a replaced/stale escrow record to recover a DB key.
        let verified = (|| -> R<()> {
            let bytes = read_file(&self.root.join(STATE))?;
            if header(&bytes)? != generation.generation()
                || generation.checkpoint()? != Some(Sha256::digest(&*bytes).into())
            {
                return Err(Error::Locked);
            }
            session.remaining()?;
            Ok(())
        })();
        if verified.is_err() {
            let _ = generation.invalidate();
            return Err(Error::Locked);
        }
        drop(coordinator);
        if let Err(error) = session.refresh() {
            let _ = generation.invalidate();
            return Err(error);
        }
        drop(generation);
        drop(directory);
        // from_reply enforces exact origin/subject/device/native session;
        // Store::open also requires the same managed scope and permission epoch.
        let clock = OsClock::new()?;
        let package = session.bootstrap(
            self.scope.organization,
            self.scope.project,
            &layers,
            request_edit,
            &self.trust,
            &clock,
        )?;
        self.install(session, package)
    }
}

/// First-enrollment candidates refuse any pre-existing workspace, including
/// incomplete or revoked directories. A fresh authorization changes the server
/// session identity and must never orphan pending edits by replacing the vault.
fn check_first_root(root: &Path) -> R<File> {
    let guard = directory(root, true)?;
    if fs::read_dir(root)
        .map_err(|_| Error::Storage)?
        .next()
        .is_some()
    {
        return Err(Error::Conflict);
    }
    Ok(guard)
}
pub fn first_enrollment_available() -> R<()> {
    check_first_root(&platform::managed_root()?).map(|_| ())
}
fn reserve_first_slot_at(root: &Path, slot: Uuid) -> R<File> {
    let guard = check_first_root(root)?;
    // A crash leaves an owned reservation rather than overwriting data.
    fs::create_dir(root.join(slot.to_string())).map_err(|_| Error::Conflict)?;
    Ok(guard)
}
#[cfg(test)]
fn reserve_first_slot(root: &Path) -> R<File> {
    reserve_first_slot_at(root, ovg_desktop_managed_bridge::enrollment::FIRST_SLOT)
}

pub fn install_first_registered(
    scope: Scope,
    layers: &[Uuid],
    trust: ServerTrust,
    session: NativeSession,
    package: VerifiedPackage,
) -> R<Workspace> {
    let profile = ovg_desktop_managed_bridge::enrollment::EnrollmentProfile::configured()
        .map_err(|_| Error::Locked)?;
    let root = platform::managed_root()?;
    let slot = profile.slot();
    let _guard = reserve_first_slot_at(&root, slot)?;
    Vault::registered(slot, scope, layers, trust)?.install(session, package)
}

/// Profile-bound resume repeats the independently pinned origin, project,
/// layer-set and signing-key check before returning protected data.
pub fn resume_registered_profile(
    profile: &ovg_desktop_managed_bridge::enrollment::EnrollmentProfile,
) -> R<Workspace> {
    let slot = profile.slot();
    let root = platform::managed_root()?.join(slot.to_string());
    let directory = directory(&root, false)?;
    let (generation, record) = load(&root, slot)?;
    let trust = ServerTrust::new(&profile.origin, &profile.key_id, profile.public_key)?;
    let requested = profile.layers.iter().copied().collect::<BTreeSet<_>>();
    let stored = record.layers.iter().copied().collect::<BTreeSet<_>>();
    if record.scope.origin != profile.origin
        || record.scope.issuer != profile.origin
        || record.scope.organization != profile.organization
        || record.scope.project != profile.project
        || record.key_id != profile.key_id
        || record.public_key != STANDARD.encode(profile.public_key)
        || record.layers.len() != profile.layers.len()
        || stored != requested
    {
        // Different installation/profile: do not replace or revoke the old
        // vault. Its owner may recover the original data with the right build.
        return Err(Error::Locked);
    }
    let vault = Vault::new(root, slot, record.scope.clone(), &profile.layers, trust)?;
    let workspace = vault.restore(record, generation, directory)?;
    if workspace.request_edit != profile.request_edit {
        return Err(Error::Locked);
    }
    Ok(workspace)
}

/// Device ID sealed at first enrollment of this profile's slot. A fresh login presents it again so
/// the server's per-device allowlist keeps matching. Works after a lock (no OS generation needed);
/// only the public device ID leaves, never a credential or key.
pub fn registered_device(
    profile: &ovg_desktop_managed_bridge::enrollment::EnrollmentProfile,
) -> R<Uuid> {
    let slot = profile.slot();
    sealed_device(
        &platform::managed_root()?.join(slot.to_string()),
        slot,
        &profile.origin,
        profile.organization,
        profile.project,
    )
}
fn sealed_device(
    root: &Path,
    slot: Uuid,
    origin: &str,
    organization: Uuid,
    project: Uuid,
) -> R<Uuid> {
    let (_, record) = decode(slot, &read_file(&root.join(STATE))?)?;
    if record.scope.origin != origin
        || record.scope.organization != organization
        || record.scope.project != project
        || record.scope.device.is_nil()
    {
        return Err(Error::Locked);
    }
    Ok(record.scope.device)
}

/// A child process may open only a slot enrolled by a trusted native parent.
/// Trust material is read only AFTER matching the OS digest and current-user
/// DPAPI authentication; no server or renderer response can provision it here.
pub fn resume_registered(slot: Uuid) -> R<Workspace> {
    if slot.is_nil() {
        return Err(Error::Invalid);
    }
    let root = platform::managed_root()?.join(slot.to_string());
    let directory = directory(&root, false)?;
    let (generation, record) = load(&root, slot)?;
    let result = (|| {
        let public_key: [u8; 32] = STANDARD
            .decode(&record.public_key)
            .map_err(|_| Error::Locked)?
            .try_into()
            .map_err(|_| Error::Locked)?;
        let trust = ServerTrust::new(&record.scope.origin, &record.key_id, public_key)?;
        let vault = Vault::new(root, slot, record.scope.clone(), &record.layers, trust)?;
        vault.restore(record, generation.clone(), directory)
    })();
    if result.is_err() {
        let _ = generation.invalidate();
    }
    result
}

struct GenerationGuard(OsGeneration);
impl DurableAuthority for GenerationGuard {
    fn active(&self) -> bool {
        self.0.active()
    }
    fn invalidate(&self) -> R<()> {
        self.0.invalidate()
    }
}
pub struct GuardedClock {
    generation: OsGeneration,
    clock: OsClock,
}
impl GuardedClock {
    fn new(generation: OsGeneration) -> Self {
        Self {
            clock: generation.clock(),
            generation,
        }
    }
}
impl HostClock for GuardedClock {
    fn now(&self) -> R<Clock> {
        let clock = self.clock.now()?;
        self.generation.observe(&clock)?;
        Ok(clock)
    }
}

/// Native owner. Dropping closes memory and the store but preserves the OS
/// record. lock()/revoke() invalidate recovery before closing the view.
pub struct Workspace {
    vault: Vault,
    coordinator: Coordinator<NativeHttps, GuardedClock>,
    session: NativeSession,
    generation: OsGeneration,
    directory: File,
    layers: Vec<Uuid>,
    request_edit: bool,
}
impl Workspace {
    pub fn coordinator(&mut self) -> &mut Coordinator<NativeHttps, GuardedClock> {
        &mut self.coordinator
    }
    pub fn lock(mut self) -> R<()> {
        let persisted = self.generation.invalidate();
        self.coordinator.lock();
        self.session.close();
        persisted
    }
    pub fn revoke(mut self) -> R<()> {
        // session.revoke persists invalidation before network and always drops
        // its tokens, even when the server is unavailable.
        let result = self.session.revoke();
        self.coordinator.lock();
        result
    }
    pub fn into_handler(self) -> R<WorkspaceHandler> {
        let Self {
            vault,
            coordinator,
            session,
            generation,
            directory,
            layers,
            request_edit,
        } = self;
        Ok(WorkspaceHandler {
            pending_revoke: None,
            inner: Some(WorkspaceOwner {
                data: BoundWorkspace::new(coordinator, &layers)?,
                vault,
                session,
                generation,
                directory,
                layers,
                request_edit,
            }),
        })
    }
}
struct WorkspaceOwner {
    data: BoundWorkspace<NativeHttps, GuardedClock>,
    vault: Vault,
    session: NativeSession,
    generation: OsGeneration,
    directory: File,
    layers: Vec<Uuid>,
    request_edit: bool,
}
pub struct WorkspaceHandler {
    inner: Option<WorkspaceOwner>,
    /// Set only by a successful explicit Unlink; drained by `finish_revoke` after the pipe closes.
    pending_revoke: Option<PendingRevoke>,
}
impl WorkspaceHandler {
    /// True only after an accepted Unlink whose server revoke has not been attempted yet.
    pub fn revoke_pending(&self) -> bool {
        self.pending_revoke.as_ref().is_some_and(|p| p.pending())
    }
    /// Best-effort server-side revoke after Unlink, at most about 15 s. Never affects the local result.
    pub fn finish_revoke(&mut self) {
        if let Some(mut pending) = self.pending_revoke.take() {
            pending.run(std::thread::sleep);
        }
    }
    fn renew(&mut self, expected: u64) -> R<ipc::Data> {
        // The read-only preflight can fail offline without consuming any
        // credential. Keep the current owner and allow normal offline use.
        self.inner
            .as_mut()
            .ok_or(Error::Locked)?
            .data
            .prepare_renewal(expected)?;
        let owner = self.inner.take().ok_or(Error::Locked)?;
        let vault = owner.vault.clone();
        let workspace = Workspace {
            vault: owner.vault,
            coordinator: owner.data.into_coordinator()?,
            session: owner.session,
            generation: owner.generation,
            directory: owner.directory,
            layers: owner.layers,
            request_edit: owner.request_edit,
        };
        // Rotation can invalidate the old generation even when the response
        // is lost. From here on, all failures are terminal for this pipe.
        let next = vault
            .rotate_prechecked(workspace)
            .map_err(|_| Error::Locked)?;
        let mut next = next.into_handler().map_err(|_| Error::Locked)?;
        let status = next
            .dispatch(ipc::Command::Status {})
            .map_err(|_| Error::Locked)?;
        self.inner = next.inner.take();
        Ok(status)
    }
}
impl Handler for WorkspaceHandler {
    fn dispatch(&mut self, command: ipc::Command) -> R<ipc::Data> {
        if let ipc::Command::Renew { expected } = command {
            return self.renew(expected);
        }
        let owner = self.inner.as_mut().ok_or(Error::Locked)?;
        if matches!(&command, ipc::Command::Lock {}) {
            owner.generation.invalidate()?
        }
        // Unlink revokes the durable OS generation only after the refusal check passes; the dispatch below
        // re-checks, then locks. A refusal leaves the generation and the encrypted store untouched.
        if matches!(&command, ipc::Command::Unlink {}) {
            owner.data.unlink_ready()?;
            // The server credential (live bearer, else the refresh token) must be captured before the shared
            // authority is invalidated. If neither exists the local Unlink still proceeds; the session then expires.
            let pending = owner.session.begin_revoke().ok();
            owner.generation.invalidate()?;
            let result = owner.data.dispatch(command);
            if result.is_ok() {
                self.pending_revoke = pending;
            }
            return result;
        }
        owner.data.dispatch(command)
    }
    fn before_response(&mut self) -> R<()> {
        self.inner
            .as_mut()
            .ok_or(Error::Locked)?
            .data
            .before_response()
    }
}

struct PendingGeneration {
    generation: OsGeneration,
    committed: bool,
}
impl Drop for PendingGeneration {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.generation.invalidate();
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedClock {
    boot: String,
    tick: u64,
    wall: i64,
}
impl From<&Clock> for SavedClock {
    fn from(v: &Clock) -> Self {
        Self {
            boot: v.boot_id.clone(),
            tick: v.monotonic_ms,
            wall: v.wall_ms,
        }
    }
}
impl SavedClock {
    fn clock(&self) -> Clock {
        Clock {
            boot_id: self.boot.clone(),
            monotonic_ms: self.tick,
            wall_ms: self.wall,
        }
    }
    fn elapsed(&self, now: &Clock) -> R<u64> {
        if self.boot != now.boot_id || self.boot.is_empty() {
            return Err(Error::Locked);
        }
        let tick = now
            .monotonic_ms
            .checked_sub(self.tick)
            .ok_or(Error::Locked)?;
        let wall = u64::try_from(now.wall_ms.checked_sub(self.wall).ok_or(Error::Locked)?)
            .map_err(|_| Error::Locked)?;
        Ok(tick.max(wall))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    origin: String,
    subject: Uuid,
    device: Uuid,
    native_session: Uuid,
    access: String,
    refresh: String,
    remaining_ms: u64,
    anchor: SavedClock,
}
impl Drop for Credentials {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
    }
}
impl Credentials {
    fn capture(session: &mut NativeSession, clock: &OsClock) -> R<Self> {
        // Sample before remaining(): serialization/IO can only shorten validity.
        let anchor = clock.now()?;
        let remaining_ms =
            u64::try_from(session.remaining()?.as_millis()).map_err(|_| Error::Locked)?;
        if remaining_ms == 0 || remaining_ms > 600_000 {
            return Err(Error::Locked);
        }
        Ok(Self {
            origin: session.identity.origin.clone(),
            subject: session.identity.subject,
            device: session.identity.device,
            native_session: session.identity.session,
            access: session.access.as_ref().ok_or(Error::Locked)?.to_string(),
            refresh: session.refresh.as_ref().ok_or(Error::Locked)?.to_string(),
            remaining_ms,
            anchor: (&anchor).into(),
        })
    }
    fn restore(&mut self, scope: &Scope, now: &Clock, authority: Authority) -> R<NativeSession> {
        let remaining = self
            .remaining_ms
            .checked_sub(self.anchor.elapsed(now)?)
            .ok_or(Error::Locked)?;
        let identity = Identity {
            origin: self.origin.clone(),
            subject: self.subject,
            device: self.device,
            session: self.native_session,
        };
        if remaining == 0
            || self.remaining_ms > 600_000
            || self.native_session.is_nil()
            || self.origin != scope.origin
            || self.subject != scope.subject
            || self.device != scope.device
            || managed_id(&identity, scope.organization, scope.project) != scope.session
            || !opaque(&self.access, "ovg_ma_")
            || !opaque(&self.refresh, "ovg_mr_")
        {
            return Err(Error::Locked);
        }
        let mut session = NativeSession {
            identity,
            access: Some(Zeroizing::new(std::mem::take(&mut self.access))),
            refresh: Some(Zeroizing::new(std::mem::take(&mut self.refresh))),
            started: Instant::now(),
            lifetime: Duration::from_millis(remaining),
            initial_wall: now.wall_ms,
            last_wall: now.wall_ms,
            agent: crate::transport::deployment_agent()?,
            authority,
        };
        session.remaining()?;
        Ok(session)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedPackage {
    payload: String,
    signature: String,
    snapshot: String,
    server_ms: i64,
    anchor: SavedClock,
}
impl Drop for SavedPackage {
    fn drop(&mut self) {
        self.payload.zeroize();
        self.signature.zeroize();
        self.snapshot.zeroize();
    }
}
impl SavedPackage {
    fn capture(package: &VerifiedPackage) -> Self {
        Self {
            payload: STANDARD.encode(&*package.payload),
            signature: STANDARD.encode(package.signature),
            snapshot: STANDARD.encode(&*package.snapshot),
            server_ms: package.server_ms,
            anchor: (&package.anchor).into(),
        }
    }
    fn restore(
        &self,
        scope: &Scope,
        trust: &ServerTrust,
        authority: Authority,
    ) -> R<VerifiedPackage> {
        if self.payload.len() > 12 * 1024 || self.snapshot.len() > 14 * 1024 * 1024 {
            return Err(Error::Locked);
        }
        let payload = Zeroizing::new(STANDARD.decode(&self.payload).map_err(|_| Error::Locked)?);
        let signature: [u8; 64] = STANDARD
            .decode(&self.signature)
            .map_err(|_| Error::Locked)?
            .try_into()
            .map_err(|_| Error::Locked)?;
        let snapshot = Zeroizing::new(STANDARD.decode(&self.snapshot).map_err(|_| Error::Locked)?);
        let lease = Lease::verify(
            &payload,
            &signature,
            &trust.key,
            &trust.key_id,
            scope,
            self.server_ms,
            self.anchor.clock(),
        )?;
        if snapshot.len() > SNAPSHOT_LIMIT
            || format!("{:x}", Sha256::digest(&*snapshot)) != lease.claims().package_digest
        {
            return Err(Error::Locked);
        }
        Ok(VerifiedPackage {
            scope: scope.clone(),
            epoch: lease.claims().permission_epoch,
            payload,
            signature,
            key: trust.key,
            key_id: trust.key_id.clone(),
            anchor: self.anchor.clock(),
            server_ms: self.server_ms,
            snapshot,
            authority,
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    slot: Uuid,
    generation: Uuid,
    scope: Scope,
    layers: Vec<Uuid>,
    key_id: String,
    public_key: String,
    database_key: String,
    credentials: Credentials,
    package: SavedPackage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    migration_from: Option<Scope>,
}
impl Drop for Record {
    fn drop(&mut self) {
        self.database_key.zeroize();
    }
}
impl Record {
    fn capture(
        vault: &Vault,
        session: &mut NativeSession,
        package: &VerifiedPackage,
        key: &[u8; 32],
        generation: &OsGeneration,
        clock: &OsClock,
    ) -> R<Self> {
        Ok(Self {
            version: 1,
            slot: vault.slot,
            generation: generation.generation(),
            scope: vault.scope.clone(),
            layers: vault.layers.iter().copied().collect(),
            key_id: vault.trust.key_id.clone(),
            public_key: STANDARD.encode(vault.trust.key.as_bytes()),
            database_key: STANDARD.encode(key),
            credentials: Credentials::capture(session, clock)?,
            package: SavedPackage::capture(package),
            migration_from: None,
        })
    }
}
fn snapshot_layers(bytes: &[u8], expected: &BTreeSet<Uuid>) -> R<()> {
    let pages: Vec<Bootstrap> = serde_json::from_slice(bytes).map_err(|_| Error::Locked)?;
    let actual: BTreeSet<_> = pages.iter().map(|p| p.layer_id).collect();
    if &actual != expected
        || pages.len() != actual.len()
        || pages.iter().map(|p| p.features.len()).sum::<usize>() > 5000
    {
        return Err(Error::Locked);
    }
    Ok(())
}
fn decode_key(value: &mut String) -> R<Zeroizing<[u8; 32]>> {
    let bytes = Zeroizing::new(
        STANDARD
            .decode(value.as_bytes())
            .map_err(|_| Error::Locked)?,
    );
    value.zeroize();
    let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| Error::Locked)?;
    if key.iter().all(|b| *b == 0) {
        return Err(Error::Locked);
    }
    Ok(Zeroizing::new(key))
}
fn binding(slot: Uuid) -> Vec<u8> {
    let mut binding = b"ovg-desktop-vault-v1\0".to_vec();
    binding.extend_from_slice(slot.as_bytes());
    binding
}
fn encode(record: &Record) -> R<Zeroizing<Vec<u8>>> {
    let plain = Zeroizing::new(serde_json::to_vec(record).map_err(|_| Error::Storage)?);
    let cipher = platform::protect(&binding(record.slot), &plain)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(24 + cipher.len()));
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(record.generation.as_bytes());
    bytes.extend_from_slice(&cipher);
    if bytes.len() > MAX_SEALED {
        return Err(Error::Invalid);
    }
    Ok(bytes)
}
fn header(bytes: &[u8]) -> R<Uuid> {
    if bytes.len() < 25 || bytes.len() > MAX_SEALED || &bytes[..8] != MAGIC {
        return Err(Error::Locked);
    }
    let generation = Uuid::from_slice(&bytes[8..24]).map_err(|_| Error::Locked)?;
    if generation.is_nil() {
        return Err(Error::Locked);
    }
    Ok(generation)
}
fn decode(slot: Uuid, bytes: &[u8]) -> R<(Uuid, Record)> {
    let generation = header(bytes)?;
    let plain = platform::unprotect(&binding(slot), &bytes[24..])?;
    let record: Record = serde_json::from_slice(&plain).map_err(|_| Error::Locked)?;
    if record.version != 1 || record.slot != slot || record.generation != generation {
        return Err(Error::Locked);
    }
    Ok((generation, record))
}
fn load(root: &Path, slot: Uuid) -> R<(OsGeneration, Record)> {
    let bytes = read_file(&root.join(STATE))?;
    let generation = OsGeneration::open(slot, header(&bytes)?)?;
    let result = (|| {
        let digest: [u8; 32] = Sha256::digest(&*bytes).into();
        if generation.checkpoint()? != Some(digest) {
            return Err(Error::Locked);
        }
        generation.observe(&generation.clock().now()?)?;
        let (_, record) = decode(slot, &bytes)?;
        Ok(record)
    })();
    match result {
        Ok(record) => Ok((generation, record)),
        Err(error) => {
            let _ = generation.invalidate();
            Err(error)
        }
    }
}
fn publish(root: &Path, bytes: &[u8], generation: &OsGeneration) -> R<()> {
    let temp = root.join(format!("authority-{}.pending", Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(OPEN_REPARSE)
            .open(&temp)
            .map_err(|_| Error::Storage)?;
        file.write_all(bytes).map_err(|_| Error::Storage)?;
        file.sync_all().map_err(|_| Error::Storage)?;
        drop(file);
        if root.join(STATE).exists() {
            regular(&root.join(STATE))?;
        }
        platform::atomic_replace(&temp, &root.join(STATE))?;
        generation.replace_checkpoint(None, Sha256::digest(bytes).into())?;
        generation.observe(&generation.clock().now()?)
    })();
    let _ = fs::remove_file(temp);
    result
}
fn regular(path: &Path) -> R<()> {
    let metadata = fs::symlink_metadata(path).map_err(|_| Error::Storage)?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE != 0 {
        return Err(Error::Locked);
    }
    Ok(())
}
fn read_file(path: &Path) -> R<Zeroizing<Vec<u8>>> {
    regular(path)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(OPEN_REPARSE)
        .open(path)
        .map_err(|_| Error::Storage)?;
    let metadata = file.metadata().map_err(|_| Error::Storage)?;
    if !metadata.is_file()
        || metadata.file_attributes() & REPARSE != 0
        || metadata.len() > MAX_SEALED as u64
    {
        return Err(Error::Locked);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    Read::by_ref(&mut file)
        .take((MAX_SEALED + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Storage)?;
    if bytes.len() > MAX_SEALED {
        return Err(Error::Locked);
    }
    Ok(bytes)
}
fn check_database(path: &Path, may_create: bool) -> R<()> {
    if fs::symlink_metadata(path).is_ok() {
        regular(path)?;
    } else if !may_create {
        return Err(Error::Locked);
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_os_string();
        side.push(suffix);
        let side = PathBuf::from(side);
        if fs::symlink_metadata(&side).is_ok() {
            regular(&side)?;
        }
    }
    Ok(())
}
fn directory(path: &Path, create: bool) -> R<File> {
    if !path.is_absolute() {
        return Err(Error::Invalid);
    }
    let mut cursor = PathBuf::new();
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::CurDir) {
            return Err(Error::Invalid);
        }
        if let Component::Prefix(prefix) = component {
            if !matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            ) {
                return Err(Error::Invalid);
            }
            cursor.push(component.as_os_str());
            continue; // A bare drive prefix is relative until RootDir follows.
        }
        if let Component::Normal(name) = component {
            if name.to_str().is_none_or(|name| name.contains([':', '\0'])) {
                return Err(Error::Invalid);
            }
        }
        cursor.push(component.as_os_str());
        if !cursor.exists() && create {
            fs::create_dir(&cursor).map_err(|_| Error::Storage)?;
        }
        let metadata = fs::symlink_metadata(&cursor).map_err(|_| Error::Storage)?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE != 0 {
            return Err(Error::Locked);
        }
    }
    // Deny deletion/renaming while the managed store is open.
    OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(OPEN_REPARSE | BACKUP_SEMANTICS)
        .open(path)
        .map_err(|_| Error::Storage)
}

#[cfg(test)]
#[path = "vault_tests.rs"]
mod tests;
