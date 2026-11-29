//! Experimental Linux resident CUDA supervisor. Dedicated prequalified
//! rootless Podman account and immutable, private shard package required.
//! Host owns GPU lease, VRAM/disk quota and orphan reconciliation.
use super::{
    gaussian_full_lod as lod, gaussian_residency as protocol, gaussian_shards as shards,
    ortho::Camera,
};
use std::{
    fs,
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
    Shard(shards::Error),
    Lod(lod::Error),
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
    pub residency: protocol::Policy,
}
struct Request {
    camera: Camera,
    width: u32,
    height: u32,
}
enum Reply {
    Ready,
    Frame(protocol::Rendered),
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
        && p.residency.valid()
}
impl Host {
    pub fn open(
        package: &Path,
        expected: &str,
        p: &Policy,
        stop: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        Self::open_inner(package, expected, p, None, stop)
    }
    pub fn open_lod(
        package: &Path,
        expected_hierarchy: &str,
        p: &Policy,
        target_px: f64,
        stop: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        if !target_px.is_finite() || target_px <= 0. {
            return Err(Error::Invalid);
        }
        Self::open_inner(package, expected_hierarchy, p, Some(target_px), stop)
    }
    fn open_inner(
        package: &Path,
        expected: &str,
        p: &Policy,
        target: Option<f64>,
        mut stop: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        if !valid(p)
            || !package.is_absolute()
            || !super::digest(expected)
            || !Path::new("/usr/bin/podman").is_file()
        {
            return Err(Error::Invalid);
        }
        let package = package.canonicalize()?;
        let path = package.to_str().ok_or(Error::Invalid)?;
        if !fs::symlink_metadata(package.join("objects"))?
            .file_type()
            .is_dir()
        {
            return Err(Error::Invalid);
        }
        let (manifest, manifest_sha, hierarchy) = if let Some(target) = target {
            let q = lod::open(&package, expected).map_err(Error::Lod)?;
            let sha = q.hierarchy.package_sha256.clone();
            (q.manifest, sha, Some((q.hierarchy, target)))
        } else {
            // A hierarchy package's flat manifest contains duplicate representations.
            if fs::symlink_metadata(package.join("hierarchy.json")).is_ok() {
                return Err(Error::Invalid);
            }
            (
                shards::open(&package, expected).map_err(Error::Shard)?,
                expected.to_owned(),
                None,
            )
        };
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
        .arg(format!("type=bind,src={path},destination=/package,ro"))
        .arg("--entrypoint=/opt/ovg/shard-session-gaussian")
        .arg(&p.image_id)
        .args(["--package", "/package", "--manifest-sha"])
        .arg(&manifest_sha)
        .arg("--max-frames")
        .arg(p.residency.session.max_frames.to_string())
        .arg("--max-pixels")
        .arg(p.residency.session.max_pixels.to_string())
        .arg("--tile-side")
        .arg(p.residency.session.tile_side.to_string())
        .arg("--max-tiles")
        .arg(p.residency.session.max_tiles.to_string())
        .arg("--max-points")
        .arg(p.residency.view.max_points.to_string())
        .arg("--max-shards")
        .arg(p.residency.view.max_shards.to_string())
        .arg("--cache-bytes")
        .arg(p.residency.cache_bytes.to_string())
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
        let policy = p.residency;
        // Exactly one outstanding request. The I/O thread owns pipes and may block;
        // the caller retains the child handle and can terminate the container.
        let spawned = std::thread::Builder::new()
            .name("ovg-gaussian-session-io".into())
            .spawn(move || {
                let session = match hierarchy {
                    Some((h, target)) => {
                        protocol::Session::open_lod(reader, writer, manifest, h, target, policy)
                    }
                    None => protocol::Session::open(reader, writer, manifest, policy),
                };
                let mut s = match session {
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
                    match s.render(q.camera, q.width, q.height, || false) {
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
    ) -> Result<protocol::Rendered, Error> {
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
