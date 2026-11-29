//! Bounded distributed control framing over an externally authenticated transport.
//! No sockets, TLS, enrollment or trust decisions are implemented here.
//! A transport failure poisons the channel; no retries on the same stream.
use super::{
    distributed_leases::{Lease, Receipt, State},
    Request,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};
const MAX_CONTROL: usize = 1024 * 1024;
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Protocol,
    Cancelled,
    Corrupt,
    Io(std::io::Error),
    Store(super::disk_store::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub project: String,
    pub worker: String,
    pub build_sha256: String,
    pub input_sha256: String,
    pub request: Request,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Message {
    Task(Task),
    Receipt(Receipt),
    Cancel { lease: String },
    Stopped { lease: String },
}
impl Task {
    /// Transport authentication, request negotiation, operation grant and actual
    /// resource enforcement must be performed separately by the trusted runtime.
    pub fn bind(&self, l: &Lease, peer: &str, now: u64) -> Result<(), Error> {
        let r = &self.request;
        if l.state != State::Running
            || now >= l.deadline_ms
            || peer != l.worker
            || self.worker != l.worker
            || self.project != l.project
            || self.build_sha256 != l.build_sha256
            || self.input_sha256 != l.input_sha256
            || r.lease_id != l.id
            || r.job_id != l.job
            || r.deadline_unix_ms != l.deadline_ms
            || r.budget != l.demand
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
fn valid_receipt(r: &Receipt) -> bool {
    [&r.lease, &r.worker, &r.project, &r.job]
        .iter()
        .all(|s| super::valid_id(s))
        && [&r.input_sha256, &r.build_sha256, &r.artifact_sha256]
            .iter()
            .all(|s| super::digest(s))
        && r.artifact_bytes > 0
}
fn validate(m: &Message) -> bool {
    match m {
        Message::Task(t) => {
            super::valid_id(&t.project)
                && super::valid_id(&t.worker)
                && super::digest(&t.build_sha256)
                && super::digest(&t.input_sha256)
                && super::valid_id(&t.request.lease_id)
                && super::valid_id(&t.request.job_id)
                && t.request.handles.len() <= super::MAX_HANDLES
                && t.request.dependency_sha256.len() <= super::MAX_DEPENDENCIES
        }
        Message::Receipt(r) => valid_receipt(r),
        Message::Cancel { lease } | Message::Stopped { lease } => super::valid_id(lease),
    }
}
pub struct Channel<R, W> {
    read: R,
    write: W,
    next_read: u64,
    next_write: u64,
    poisoned: bool,
}
impl<R: Read, W: Write> Channel<R, W> {
    pub fn new(read: R, write: W) -> Self {
        Self {
            read,
            write,
            next_read: 1,
            next_write: 1,
            poisoned: false,
        }
    }
    pub fn send(&mut self, m: &Message) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Protocol);
        }
        if !validate(m) {
            return Err(Error::Invalid);
        }
        let data = serde_json::to_vec(m).map_err(|_| Error::Invalid)?;
        if data.is_empty() || data.len() > MAX_CONTROL || self.next_write == u64::MAX {
            return Err(Error::Limit);
        }
        self.poisoned = true;
        self.write.write_all(b"OVGD")?;
        self.write.write_all(&self.next_write.to_le_bytes())?;
        self.write.write_all(&(data.len() as u32).to_le_bytes())?;
        self.write.write_all(&data)?;
        self.write.flush()?;
        self.next_write += 1;
        self.poisoned = false;
        Ok(())
    }
    pub fn receive(&mut self) -> Result<Message, Error> {
        if self.poisoned || self.next_read == u64::MAX {
            return Err(Error::Protocol);
        }
        self.poisoned = true;
        let mut h = [0u8; 16];
        self.read.read_exact(&mut h)?;
        let seq = u64::from_le_bytes(h[4..12].try_into().unwrap());
        let n = u32::from_le_bytes(h[12..].try_into().unwrap()) as usize;
        if &h[..4] != b"OVGD" || seq != self.next_read {
            return Err(Error::Protocol);
        }
        if n == 0 || n > MAX_CONTROL {
            return Err(Error::Limit);
        }
        let mut b = vec![0; n];
        self.read.read_exact(&mut b)?;
        let m: Message = serde_json::from_slice(&b).map_err(|_| Error::Protocol)?;
        if !validate(&m) {
            return Err(Error::Invalid);
        }
        self.next_read += 1;
        self.poisoned = false;
        Ok(m)
    }
}
/// Consume exactly the declared artifact length from a bounded transfer stream.
/// Caller verifies peer authentication and matches receipt to active lease first.
/// Fresh private output dir; no peer-chosen filename. Publish only exact SHA256.
/// A truncated/failed/cancelled stream never produces a successful artifact.
pub fn receive_artifact(
    reader: &mut impl Read,
    receipt: &Receipt,
    root: &Path,
    max_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<(), Error> {
    if !valid_receipt(receipt)
        || !root.is_absolute()
        || !fs::symlink_metadata(root)?.file_type().is_dir()
    {
        return Err(Error::Invalid);
    }
    if receipt.artifact_bytes > max_bytes || max_bytes == 0 {
        return Err(Error::Limit);
    }
    let target = root.join(&receipt.artifact_sha256);
    let tmp = root.join(format!(".pending-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let mut h = Sha256::new();
        let mut remaining = receipt.artifact_bytes;
        let mut buf = [0u8; 65536];
        while remaining > 0 {
            if stop() {
                return Err(Error::Cancelled);
            }
            let n = remaining.min(buf.len() as u64) as usize;
            reader.read_exact(&mut buf[..n])?;
            f.write_all(&buf[..n])?;
            h.update(&buf[..n]);
            remaining -= n as u64;
        }
        if format!("{:x}", h.finalize()) != receipt.artifact_sha256 {
            return Err(Error::Corrupt);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        f.sync_all()?;
        drop(f);
        fs::hard_link(&tmp, &target)?;
        super::disk_store::sync_dir(root).map_err(Error::Store)?;
        Ok(())
    })();
    let _ = fs::remove_file(tmp);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn sequence_and_oversize() {
        let mut c = Channel::new(Cursor::new(vec![]), Vec::new());
        c.send(&Message::Cancel { lease: "a".into() }).unwrap();
        c.send(&Message::Stopped { lease: "a".into() }).unwrap();
        let mut d = Channel::new(Cursor::new(c.write), Vec::new());
        assert!(matches!(d.receive(), Ok(Message::Cancel { .. })));
        assert!(matches!(d.receive(), Ok(Message::Stopped { .. })));
        let mut b = b"OVGD".to_vec();
        b.extend(1u64.to_le_bytes());
        b.extend((MAX_CONTROL as u32 + 1).to_le_bytes());
        let mut d = Channel::new(Cursor::new(b), Vec::new());
        assert!(matches!(d.receive(), Err(Error::Limit)));
        assert!(matches!(d.receive(), Err(Error::Protocol)));
    }
    #[test]
    fn artifact_hash_and_truncation() {
        let root = std::env::temp_dir().join(format!("ovg-wire-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let r = Receipt {
            lease: "l".into(),
            worker: "w".into(),
            project: "p".into(),
            job: "j".into(),
            input_sha256: "a".repeat(64),
            build_sha256: "b".repeat(64),
            artifact_sha256: super::super::disk_store::hash(b"abc"),
            artifact_bytes: 3,
        };
        assert!(receive_artifact(&mut Cursor::new(b"ab"), &r, &root, 10, || false).is_err());
        assert!(!root.join(&r.artifact_sha256).exists());
        assert!(matches!(
            receive_artifact(&mut Cursor::new(b"xyz"), &r, &root, 10, || false),
            Err(Error::Corrupt)
        ));
        receive_artifact(&mut Cursor::new(b"abc"), &r, &root, 10, || false).unwrap();
        assert_eq!(fs::read(root.join(&r.artifact_sha256)).unwrap(), b"abc");
        let _ = fs::remove_dir_all(root);
    }
}
