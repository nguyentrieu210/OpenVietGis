//! Experimental Linux resident CUDA supervisor. Dedicated prequalified
//! rootless Podman account and immutable, private model snapshot required.
//! Host owns GPU lease, VRAM/disk quota and orphan reconciliation.
use super::{gaussian, gaussian_session as protocol, ortho::Camera};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    time::{Duration, Instant},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Timeout,
    Failed,
    Io(std::io::Error),
    Protocol(protocol::Error),
    Ply(gaussian::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
pub struct Policy {
    pub image_id: String,
    pub gpu_uuid: String,
    pub host_bytes: u64,
    pub threads: u16,
    pub lifetime: Duration,
    pub frame_timeout: Duration,
    pub model: gaussian::Policy,
    pub session: protocol::Policy,
}
struct Request {
    camera: Camera,
    width: u32,
    height: u32,
}
enum Reply {
    Ready,
    Frame(protocol::Frame),
    Error(protocol::Error),
}
pub struct Host {
    child: Child,
    name: String,
    requests: Option<SyncSender<Request>>,
    replies: Receiver<Reply>,
    started: Instant,
    lifetime: Duration,
    frame_timeout: Duration,
    closed: bool,
}
fn valid(p: &Policy) -> bool {
    p.image_id
        .strip_prefix("sha256:")
        .is_some_and(super::digest)
        && p.gpu_uuid.strip_prefix("GPU-").is_some_and(|s| {
            s.len() == 36
                && s.bytes().enumerate().all(|(i, b)| {
                    if [8, 13, 18, 23].contains(&i) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
        })
        && p.host_bytes >= 2 << 30
        && p.threads > 0
        && p.threads <= 32
        && !p.lifetime.is_zero()
        && p.lifetime <= Duration::from_secs(86400)
        && !p.frame_timeout.is_zero()
        && p.frame_timeout <= p.lifetime
        && p.model.max_points > 0
        && p.model.max_points <= 500000
        && p.model.max_bytes > 0
        && p.model.max_bytes <= 256 << 20
        && (1..=10000).contains(&p.session.max_frames)
        && (1..=4194304).contains(&p.session.max_pixels)
        && [256, 512, 1024].contains(&p.session.tile_side)
        && (1..=64).contains(&p.session.max_tiles)
}
fn digest(path: &Path, cap: u64, stop: &mut impl FnMut() -> bool) -> Result<String, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    let mut n = 0u64;
    loop {
        if stop() {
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
impl Host {
    pub fn open(
        model: &Path,
        expected: &str,
        p: &Policy,
        mut stop: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        if !valid(p)
            || !model.is_absolute()
            || !super::digest(expected)
            || !Path::new("/usr/bin/podman").is_file()
        {
            return Err(Error::Invalid);
        }
        if digest(model, p.model.max_bytes, &mut stop)? != expected {
            return Err(Error::Invalid);
        }
        gaussian::visit(File::open(model)?, p.model, &mut stop, |_| Ok(())).map_err(Error::Ply)?;
        if digest(model, p.model.max_bytes, &mut stop)? != expected {
            return Err(Error::Invalid);
        }
        let model = model.canonicalize()?;
        let path = model.to_str().ok_or(Error::Invalid)?;
        if path.contains([',', ':', '\n', '\r']) {
            return Err(Error::Invalid);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        let name = format!("ovg-gs-session-{}", uuid::Uuid::new_v4());
        let started = Instant::now();
        let mut cmd = Command::new("/usr/bin/podman");
        cmd.args([
            "run",
            "-i",
            "--rm",
            "--pull=never",
            "--network=none",
            "--cap-drop=all",
            "--security-opt=no-new-privileges",
            "--read-only",
            "--userns=keep-id",
            "--pids-limit=512",
            "--name",
        ])
        .arg(&name)
        .arg(format!("--memory={}", p.host_bytes))
        .arg(format!("--memory-swap={}", p.host_bytes))
        .arg(format!("--cpus={}", p.threads))
        .arg(format!("--timeout={}", p.lifetime.as_secs().max(1)))
        .arg(format!("--device=nvidia.com/gpu={}", p.gpu_uuid))
        .arg("--mount")
        .arg(format!("type=bind,src={path},destination=/model.ply,ro"))
        .arg("--entrypoint=/opt/ovg/session-gaussian")
        .arg(&p.image_id)
        .args(["--model", "/model.ply", "--max-gaussians"])
        .arg(p.model.max_points.to_string())
        .arg("--max-bytes")
        .arg(p.model.max_bytes.to_string())
        .arg("--max-frames")
        .arg(p.session.max_frames.to_string())
        .arg("--max-pixels")
        .arg(p.session.max_pixels.to_string())
        .arg("--tile-side")
        .arg(p.session.tile_side.to_string())
        .arg("--max-tiles")
        .arg(p.session.max_tiles.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let (Some(reader), Some(writer)) = (child.stdout.take(), child.stdin.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Failed);
        };
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        let (out, replies) = mpsc::sync_channel::<Reply>(1);
        let policy = p.session;
        // Exactly one outstanding request. The I/O thread owns pipes and may block;
        // the caller retains the child handle and can terminate the container.
        let spawned = std::thread::Builder::new()
            .name("ovg-gaussian-session-io".into())
            .spawn(move || {
                let mut s = match protocol::Session::open(reader, writer, policy) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = out.send(Reply::Error(e));
                        return;
                    }
                };
                if out.send(Reply::Ready).is_err() {
                    return;
                }
                while let Ok(q) = rx.recv() {
                    match s.render(q.camera, q.width, q.height) {
                        Ok(f) => {
                            if out.send(Reply::Frame(f)).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = out.send(Reply::Error(e));
                            break;
                        }
                    }
                }
            });
        let mut host = Self {
            child,
            name,
            requests: Some(tx),
            replies,
            started,
            lifetime: p.lifetime,
            frame_timeout: p.frame_timeout,
            closed: false,
        };
        if spawned.is_err() {
            host.close();
            return Err(Error::Failed);
        }
        match host.receive(&mut stop) {
            Ok(Reply::Ready) => Ok(host),
            Ok(_) => {
                host.close();
                Err(Error::Failed)
            }
            Err(e) => {
                host.close();
                Err(e)
            }
        }
    }
    fn receive(&mut self, stop: &mut impl FnMut() -> bool) -> Result<Reply, Error> {
        let at = Instant::now();
        loop {
            if stop() {
                return Err(Error::Cancelled);
            }
            if at.elapsed() >= self.frame_timeout || self.started.elapsed() >= self.lifetime {
                return Err(Error::Timeout);
            }
            match self.replies.recv_timeout(Duration::from_millis(20)) {
                Ok(Reply::Error(e)) => return Err(Error::Protocol(e)),
                Ok(v) => return Ok(v),
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Failed),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
    pub fn render(
        &mut self,
        camera: Camera,
        width: u32,
        height: u32,
        mut stop: impl FnMut() -> bool,
    ) -> Result<protocol::Frame, Error> {
        if self.closed {
            return Err(Error::Failed);
        }
        if stop() {
            self.close();
            return Err(Error::Cancelled);
        }
        if self
            .requests
            .as_ref()
            .ok_or(Error::Failed)?
            .try_send(Request {
                camera,
                width,
                height,
            })
            .is_err()
        {
            self.close();
            return Err(Error::Failed);
        }
        match self.receive(&mut stop) {
            Ok(Reply::Frame(f)) => Ok(f),
            Ok(_) => {
                self.close();
                Err(Error::Failed)
            }
            Err(e) => {
                self.close();
                Err(e)
            }
        }
    }
    /// Best-effort termination. Dedicated host reconciler must handle orphan
    /// containers or failed removal. Never reuse a cancelled/failed session.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.requests.take();
        let _ = self.child.kill();
        let start = Instant::now();
        if let Ok(mut c) = Command::new("/usr/bin/podman")
            .args(["rm", "-f", &self.name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            loop {
                if c.try_wait().is_ok_and(|s| s.is_some()) {
                    break;
                }
                if start.elapsed() >= Duration::from_secs(5) {
                    let _ = c.kill();
                    let _ = c.try_wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.child.try_wait();
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.close();
    }
}
