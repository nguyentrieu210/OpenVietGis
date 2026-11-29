//! In-memory coordinator lease ledger. Trusted authenticated worker registry,
//! artifact verification and stop confirmation are external. Serialize access
//! under one coordinator lock; expired work stays reserved until confirmed dead.
use super::{distributed as dispatch, Budget};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    Running,
    Quarantined,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lease {
    pub id: String,
    pub worker: String,
    pub project: String,
    pub job: String,
    pub input_sha256: String,
    pub build_sha256: String,
    pub demand: Budget,
    pub deadline_ms: u64,
    pub state: State,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub lease: String,
    pub worker: String,
    pub project: String,
    pub job: String,
    pub input_sha256: String,
    pub build_sha256: String,
    pub artifact_sha256: String,
    pub artifact_bytes: u64,
}
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Busy,
    Stale,
    Expired,
    Unverified,
    Dispatch(dispatch::Error),
}
type JobKey = (String, String);
type ConsentKey = (String, String, String, String, String);
#[derive(Clone)]
pub struct Ledger {
    active: BTreeMap<String, Lease>,
    used: BTreeSet<String>,
    completed: BTreeMap<JobKey, Receipt>,
    consumed: BTreeSet<ConsentKey>,
    last_ms: u64,
    max_leases: usize,
}
fn consent_key(c: &dispatch::Consent) -> ConsentKey {
    (
        c.project.clone(),
        c.job.clone(),
        c.worker.clone(),
        c.destination.clone(),
        c.input_manifest_sha256.clone(),
    )
}
impl Ledger {
    pub fn new(max_leases: usize) -> Result<Self, Error> {
        if max_leases == 0 || max_leases > 100000 {
            return Err(Error::Limit);
        }
        Ok(Self {
            active: BTreeMap::new(),
            used: BTreeSet::new(),
            completed: BTreeMap::new(),
            consumed: BTreeSet::new(),
            last_ms: 0,
            max_leases,
        })
    }
    fn clock(&mut self, now: u64) -> Result<(), Error> {
        if now < self.last_ms {
            return Err(Error::Invalid);
        }
        self.last_ms = now;
        Ok(())
    }
    /// A worker slot is exclusive for the entire lease, including quarantine.
    /// Remote consent is consumed once per exact project/job/worker/destination/input.
    pub fn dispatch(
        &mut self,
        id: &str,
        job: &dispatch::Job<'_>,
        workers: &[dispatch::Worker],
        builds: &BTreeSet<String>,
        consents: &[dispatch::Consent],
        now: u64,
        deadline: u64,
    ) -> Result<Lease, Error> {
        self.clock(now)?;
        if !super::valid_id(id)
            || deadline <= now
            || deadline - now > 86_400_000
            || self.used.contains(id)
        {
            return Err(Error::Invalid);
        }
        if self.used.len() >= self.max_leases || workers.len() > 4096 || consents.len() > 4096 {
            return Err(Error::Limit);
        }
        let mut seen = BTreeSet::new();
        for w in workers {
            if !super::valid_id(&w.id) || !seen.insert(&w.id) {
                return Err(Error::Invalid);
            }
        }
        if self
            .completed
            .contains_key(&(job.project.into(), job.id.into()))
            || self
                .active
                .values()
                .any(|a| a.project == job.project && a.job == job.id)
        {
            return Err(Error::Busy);
        }
        let occupied: BTreeSet<_> = self.active.values().map(|a| a.worker.as_str()).collect();
        let candidates: Vec<_> = workers
            .iter()
            .filter(|w| !occupied.contains(w.id.as_str()) && deadline <= w.qualification_expires_ms)
            .cloned()
            .collect();
        let permitted: Vec<_> = consents
            .iter()
            .filter(|c| deadline <= c.expires_ms && !self.consumed.contains(&consent_key(c)))
            .cloned()
            .collect();
        let w =
            dispatch::select(job, &candidates, builds, &permitted, now).map_err(Error::Dispatch)?;
        let consumed = if w.remote {
            let c = permitted
                .iter()
                .find(|c| {
                    c.project == job.project
                        && c.job == job.id
                        && c.worker == w.id
                        && c.destination == w.location
                        && c.input_manifest_sha256 == job.input_manifest_sha256
                        && job.transfer_bytes <= c.allowed_bytes
                })
                .ok_or(Error::Invalid)?;
            Some(consent_key(c))
        } else {
            None
        };
        let lease = Lease {
            id: id.into(),
            worker: w.id.clone(),
            project: job.project.into(),
            job: job.id.into(),
            input_sha256: job.input_manifest_sha256.into(),
            build_sha256: w.build_sha256.clone(),
            demand: job.demand,
            deadline_ms: deadline,
            state: State::Running,
        };
        if let Some(c) = consumed {
            self.consumed.insert(c);
        }
        self.used.insert(id.into());
        self.active.insert(id.into(), lease.clone());
        Ok(lease)
    }
    pub fn lease(&self, id: &str) -> Option<&Lease> {
        self.active.get(id)
    }
    pub fn completed(&self, project: &str, job: &str) -> Option<&Receipt> {
        self.completed.get(&(project.into(), job.into()))
    }
    /// Expiry does NOT release the slot. Caller must stop/reconcile the worker.
    pub fn expire(&mut self, now: u64) -> Result<Vec<String>, Error> {
        self.clock(now)?;
        let mut expired = Vec::new();
        for l in self.active.values_mut() {
            if l.state == State::Running && now >= l.deadline_ms {
                l.state = State::Quarantined;
                expired.push(l.id.clone());
            }
        }
        Ok(expired)
    }
    pub fn quarantine(&mut self, id: &str) -> Result<(), Error> {
        let l = self.active.get_mut(id).ok_or(Error::Stale)?;
        l.state = State::Quarantined;
        Ok(())
    }
    /// trusted_stop is an external supervisor attestation, not a worker claim.
    pub fn confirm_stop(
        &mut self,
        id: &str,
        worker: &str,
        trusted_stop: bool,
    ) -> Result<(), Error> {
        let l = self.active.get(id).ok_or(Error::Stale)?;
        if l.worker != worker || l.state != State::Quarantined {
            return Err(Error::Stale);
        }
        if !trusted_stop {
            return Err(Error::Unverified);
        }
        self.active.remove(id);
        Ok(())
    }
    /// Only verified immutable output and trusted worker termination allow success.
    /// Caller must publish the exact artifact transactionally before acknowledgement.
    pub fn finish(
        &mut self,
        r: &Receipt,
        now: u64,
        verified: bool,
        trusted_stop: bool,
    ) -> Result<(), Error> {
        self.clock(now)?;
        let l = self.active.get(&r.lease).ok_or(Error::Stale)?;
        if l.state != State::Running
            || l.worker != r.worker
            || l.project != r.project
            || l.job != r.job
            || l.input_sha256 != r.input_sha256
            || l.build_sha256 != r.build_sha256
        {
            return Err(Error::Stale);
        }
        if now >= l.deadline_ms {
            self.active.get_mut(&r.lease).unwrap().state = State::Quarantined;
            return Err(Error::Expired);
        }
        if !verified
            || !trusted_stop
            || !super::digest(&r.artifact_sha256)
            || r.artifact_bytes == 0
            || r.artifact_bytes > l.demand.scratch_bytes
        {
            return Err(Error::Unverified);
        }
        let key = (l.project.clone(), l.job.clone());
        self.active.remove(&r.lease);
        self.completed.insert(key, r.clone());
        Ok(())
    }
}

/// Linux local durable coordinator. Requires an exclusive trusted directory.
/// Crash leaves the lock file in place: only an external operator who has
/// fenced the old coordinator may clear it. Never automatically steal a lock.
#[cfg(target_os = "linux")]
pub mod durable {
    use super::*;
    use crate::photogrammetry::disk_store;
    use std::{
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::{Path, PathBuf},
    };
    const CAP: u64 = 64 * 1024 * 1024;
    #[derive(Debug)]
    pub enum Failure {
        Ledger(Error),
        Io(std::io::Error),
        Store(disk_store::Error),
        Invalid,
        Locked,
        Poisoned,
        Limit,
    }
    impl From<std::io::Error> for Failure {
        fn from(e: std::io::Error) -> Self {
            Self::Io(e)
        }
    }
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Snapshot {
        version: u32,
        sequence: u64,
        active: Vec<Lease>,
        used: Vec<String>,
        completed: Vec<Receipt>,
        consumed: Vec<ConsentKey>,
        last_ms: u64,
        max_leases: usize,
    }
    fn receipt_ok(r: &Receipt) -> bool {
        [&r.lease, &r.worker, &r.project, &r.job]
            .iter()
            .all(|s| super::super::valid_id(s))
            && [&r.input_sha256, &r.build_sha256, &r.artifact_sha256]
                .iter()
                .all(|s| super::super::digest(s))
            && r.artifact_bytes > 0
    }
    impl Snapshot {
        fn from_ledger(l: &Ledger, sequence: u64) -> Self {
            Self {
                version: 1,
                sequence,
                active: l.active.values().cloned().collect(),
                used: l.used.iter().cloned().collect(),
                completed: l.completed.values().cloned().collect(),
                consumed: l.consumed.iter().cloned().collect(),
                last_ms: l.last_ms,
                max_leases: l.max_leases,
            }
        }
        fn restore(self) -> Result<(Ledger, u64), Failure> {
            if self.version != 1
                || self.sequence == 0
                || self.max_leases == 0
                || self.max_leases > 100000
                || self.used.len() > self.max_leases
                || self.active.len() + self.completed.len() > self.used.len()
                || self.consumed.len() > self.used.len()
            {
                return Err(Failure::Invalid);
            }
            let mut l = Ledger::new(self.max_leases).map_err(Failure::Ledger)?;
            l.last_ms = self.last_ms;
            for id in self.used {
                if !super::super::valid_id(&id) || !l.used.insert(id) {
                    return Err(Failure::Invalid);
                }
            }
            let mut occupied = BTreeSet::new();
            let mut jobs = BTreeSet::new();
            let mut receipts = BTreeSet::new();
            for a in self.active {
                if !l.used.contains(&a.id)
                    || ![&a.worker, &a.project, &a.job]
                        .iter()
                        .all(|s| super::super::valid_id(s))
                    || !super::super::digest(&a.input_sha256)
                    || !super::super::digest(&a.build_sha256)
                    || a.deadline_ms == 0
                    || a.demand.host_bytes == 0
                    || a.demand.threads == 0
                    || !occupied.insert(a.worker.clone())
                    || !jobs.insert((a.project.clone(), a.job.clone()))
                    || !receipts.insert(a.id.clone())
                {
                    return Err(Failure::Invalid);
                }
                l.active.insert(a.id.clone(), a);
            }
            for r in self.completed {
                let key = (r.project.clone(), r.job.clone());
                if !receipt_ok(&r)
                    || !l.used.contains(&r.lease)
                    || !receipts.insert(r.lease.clone())
                    || !jobs.insert(key.clone())
                {
                    return Err(Failure::Invalid);
                }
                l.completed.insert(key, r);
            }
            for c in self.consumed {
                if ![&c.0, &c.1, &c.2].iter().all(|s| super::super::valid_id(s))
                    || c.3.is_empty()
                    || c.3.len() > 1024
                    || !super::super::digest(&c.4)
                    || !l.consumed.insert(c)
                {
                    return Err(Failure::Invalid);
                }
            }
            Ok((l, self.sequence))
        }
    }
    pub struct Journal {
        root: PathBuf,
        ledger: Ledger,
        sequence: u64,
        poisoned: bool,
    }
    fn lock(root: &Path) -> Result<(), Failure> {
        let path = root.join("coordinator.lock");
        let mut f = match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Failure::Locked),
            Err(e) => return Err(e.into()),
        };
        writeln!(f, "{}", uuid::Uuid::new_v4())?;
        f.sync_all()?;
        disk_store::sync_dir(root).map_err(Failure::Store)
    }
    impl Journal {
        pub fn create(root: &Path, max_leases: usize) -> Result<Self, Failure> {
            if !root.is_absolute() {
                return Err(Failure::Invalid);
            }
            let ledger = Ledger::new(max_leases).map_err(Failure::Ledger)?;
            fs::create_dir(root)?;
            lock(root)?;
            let mut j = Self {
                root: root.to_owned(),
                ledger,
                sequence: 0,
                poisoned: false,
            };
            j.commit(j.ledger.clone())?;
            Ok(j)
        }
        /// Missing/corrupt state never initializes a fresh ledger. Recovery fences
        /// every surviving active job and persists quarantine before accepting work.
        pub fn open(root: &Path) -> Result<Self, Failure> {
            if !root.is_absolute() || !fs::symlink_metadata(root)?.file_type().is_dir() {
                return Err(Failure::Invalid);
            }
            lock(root)?;
            let path = root.join("state.bin");
            if !fs::symlink_metadata(&path)?.file_type().is_file() {
                return Err(Failure::Invalid);
            }
            let b = disk_store::bounded_read(&path, CAP).map_err(Failure::Store)?;
            if b.len() < 72
                || &b[..8] != b"OVGLED01"
                || disk_store::hash(&b[72..]).as_bytes() != &b[8..72]
            {
                return Err(Failure::Invalid);
            }
            let snap: Snapshot = serde_json::from_slice(&b[72..]).map_err(|_| Failure::Invalid)?;
            let (ledger, sequence) = snap.restore()?;
            let mut j = Self {
                root: root.to_owned(),
                ledger,
                sequence,
                poisoned: false,
            };
            let mut next = j.ledger.clone();
            for l in next.active.values_mut() {
                l.state = State::Quarantined;
            }
            j.commit(next)?;
            Ok(j)
        }
        fn commit(&mut self, next: Ledger) -> Result<(), Failure> {
            if self.poisoned {
                return Err(Failure::Poisoned);
            }
            let sequence = self.sequence.checked_add(1).ok_or(Failure::Limit)?;
            let payload = serde_json::to_vec(&Snapshot::from_ledger(&next, sequence))
                .map_err(|_| Failure::Invalid)?;
            if payload.len() as u64 > CAP - 72 {
                return Err(Failure::Limit);
            }
            let temp = self.root.join(format!(".pending-{}", uuid::Uuid::new_v4()));
            // Any uncertain disk outcome poisons this instance and retains the lock.
            self.poisoned = true;
            let result = (|| {
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temp)?;
                f.write_all(b"OVGLED01")?;
                f.write_all(disk_store::hash(&payload).as_bytes())?;
                f.write_all(&payload)?;
                f.sync_all()?;
                drop(f);
                fs::rename(&temp, self.root.join("state.bin"))?;
                disk_store::sync_dir(&self.root).map_err(Failure::Store)?;
                Ok::<(), Failure>(())
            })();
            let _ = fs::remove_file(temp);
            result?;
            self.sequence = sequence;
            self.ledger = next;
            self.poisoned = false;
            Ok(())
        }
        fn apply<T>(
            &mut self,
            op: impl FnOnce(&mut Ledger) -> Result<T, Error>,
        ) -> Result<T, Failure> {
            if self.poisoned {
                return Err(Failure::Poisoned);
            }
            let mut next = self.ledger.clone();
            let result = op(&mut next);
            if result.is_ok() || matches!(&result, Err(Error::Expired)) {
                self.commit(next)?;
            }
            result.map_err(Failure::Ledger)
        }
        pub fn dispatch(
            &mut self,
            id: &str,
            job: &dispatch::Job<'_>,
            workers: &[dispatch::Worker],
            builds: &BTreeSet<String>,
            consents: &[dispatch::Consent],
            now: u64,
            deadline: u64,
        ) -> Result<Lease, Failure> {
            self.apply(|l| l.dispatch(id, job, workers, builds, consents, now, deadline))
        }
        pub fn expire(&mut self, now: u64) -> Result<Vec<String>, Failure> {
            self.apply(|l| l.expire(now))
        }
        pub fn quarantine(&mut self, id: &str) -> Result<(), Failure> {
            self.apply(|l| l.quarantine(id))
        }
        pub fn confirm_stop(
            &mut self,
            id: &str,
            worker: &str,
            trusted_stop: bool,
        ) -> Result<(), Failure> {
            self.apply(|l| l.confirm_stop(id, worker, trusted_stop))
        }
        pub fn finish(
            &mut self,
            r: &Receipt,
            now: u64,
            verified: bool,
            trusted_stop: bool,
        ) -> Result<(), Failure> {
            self.apply(|l| l.finish(r, now, verified, trusted_stop))
        }
        pub fn lease(&self, id: &str) -> Option<&Lease> {
            if self.poisoned {
                None
            } else {
                self.ledger.lease(id)
            }
        }
        pub fn completed(&self, project: &str, job: &str) -> Option<&Receipt> {
            if self.poisoned {
                None
            } else {
                self.ledger.completed(project, job)
            }
        }
    }
    impl Drop for Journal {
        fn drop(&mut self) {
            if !self.poisoned {
                let _ = fs::remove_file(self.root.join("coordinator.lock"));
                let _ = disk_store::sync_dir(&self.root);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::photogrammetry::{Device, Operation, Precision};
    fn budget() -> Budget {
        Budget {
            host_bytes: 100,
            device_bytes: 0,
            scratch_bytes: 100,
            threads: 2,
        }
    }
    fn worker(remote: bool) -> dispatch::Worker {
        dispatch::Worker {
            id: "w".into(),
            project: "p".into(),
            location: "vn".into(),
            build_sha256: "a".repeat(64),
            authenticated: true,
            revoked: false,
            qualification_expires_ms: 100,
            operations: [Operation::InspectImages].into_iter().collect(),
            device: Device::Cpu,
            precision: Precision::F32,
            available: budget(),
            remote,
        }
    }
    fn job<'a>(id: &'a str, d: &'a str) -> dispatch::Job<'a> {
        dispatch::Job {
            project: "p",
            id,
            input_manifest_sha256: d,
            transfer_bytes: 10,
            operation: Operation::InspectImages,
            device: Device::Cpu,
            precision: Precision::F32,
            demand: budget(),
            offline: false,
        }
    }
    fn builds() -> BTreeSet<String> {
        ["a".repeat(64)].into_iter().collect()
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn durable_restart_fences_active_and_keeps_receipts() {
        let root = std::env::temp_dir().join(format!("ovg-ledger-{}", uuid::Uuid::new_v4()));
        let d = "b".repeat(64);
        let w = [worker(false)];
        let mut j = durable::Journal::create(&root, 10).unwrap();
        j.dispatch("a", &job("j", &d), &w, &builds(), &[], 1, 10)
            .unwrap();
        assert!(matches!(
            durable::Journal::open(&root),
            Err(durable::Failure::Locked)
        ));
        drop(j);
        let mut j = durable::Journal::open(&root).unwrap();
        assert_eq!(j.lease("a").unwrap().state, State::Quarantined);
        j.confirm_stop("a", "w", true).unwrap();
        j.dispatch("b", &job("j", &d), &w, &builds(), &[], 2, 10)
            .unwrap();
        let r = Receipt {
            lease: "b".into(),
            worker: "w".into(),
            project: "p".into(),
            job: "j".into(),
            input_sha256: d,
            build_sha256: "a".repeat(64),
            artifact_sha256: "c".repeat(64),
            artifact_bytes: 20,
        };
        j.finish(&r, 3, true, true).unwrap();
        drop(j);
        let j = durable::Journal::open(&root).unwrap();
        assert_eq!(
            j.completed("p", "j").unwrap().artifact_sha256,
            r.artifact_sha256
        );
        drop(j);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn expiry_quarantines_worker_until_confirmed() {
        let d = "b".repeat(64);
        let mut l = Ledger::new(10).unwrap();
        let w = [worker(false)];
        l.dispatch("a", &job("j", &d), &w, &builds(), &[], 1, 10)
            .unwrap();
        assert_eq!(l.expire(10).unwrap(), vec!["a"]);
        assert!(l
            .dispatch("b", &job("k", &d), &w, &builds(), &[], 10, 20)
            .is_err());
        assert!(l.confirm_stop("a", "w", false).is_err());
        l.confirm_stop("a", "w", true).unwrap();
        assert!(l
            .dispatch("b", &job("k", &d), &w, &builds(), &[], 10, 20)
            .is_ok());
    }
    #[test]
    fn remote_consent_cannot_be_replayed() {
        let d = "b".repeat(64);
        let mut l = Ledger::new(10).unwrap();
        let w = [worker(true)];
        let c = [dispatch::Consent {
            project: "p".into(),
            job: "j".into(),
            worker: "w".into(),
            destination: "vn".into(),
            input_manifest_sha256: d.clone(),
            allowed_bytes: 10,
            expires_ms: 90,
        }];
        l.dispatch("a", &job("j", &d), &w, &builds(), &c, 1, 10)
            .unwrap();
        l.quarantine("a").unwrap();
        l.confirm_stop("a", "w", true).unwrap();
        assert!(l
            .dispatch("b", &job("j", &d), &w, &builds(), &c, 2, 20)
            .is_err());
    }
    #[test]
    fn receipt_must_bind_exact_lease_and_verified_output() {
        let d = "b".repeat(64);
        let mut l = Ledger::new(10).unwrap();
        let w = [worker(false)];
        l.dispatch("a", &job("j", &d), &w, &builds(), &[], 1, 10)
            .unwrap();
        let mut r = Receipt {
            lease: "a".into(),
            worker: "w".into(),
            project: "p".into(),
            job: "j".into(),
            input_sha256: d.clone(),
            build_sha256: "a".repeat(64),
            artifact_sha256: "c".repeat(64),
            artifact_bytes: 20,
        };
        assert!(l.finish(&r, 2, false, true).is_err());
        r.worker = "wrong".into();
        assert!(l.finish(&r, 2, true, true).is_err());
        r.worker = "w".into();
        l.finish(&r, 2, true, true).unwrap();
        assert!(l
            .dispatch("b", &job("j", &d), &w, &builds(), &[], 3, 20)
            .is_err());
    }
}
