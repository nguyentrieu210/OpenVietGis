//! Streaming spatial buckets with immutable quantized full-SH shards.
//! Selected visible shards can be materialized as a bounded canonical PLY
//! for the existing CUDA session host. No persistent GPU residency cache yet.
use super::{
    disk_store, gaussian, gaussian_codec as codec, gaussian_frustum as frustum, ortho::Camera,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Empty,
    Corrupt,
    Io(std::io::Error),
    Store(disk_store::Error),
    Ply(gaussian::Error),
    Codec(codec::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub input: gaussian::Policy,
    pub bucket_side: f64,
    pub sh_step: f32,
    pub support_sigma: f64,
    pub shard_points: u32,
    pub active_buckets: usize,
    pub max_shards: usize,
    pub max_work_bytes: u64,
    pub max_output_bytes: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shard {
    pub bucket: [i64; 3],
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub count: u32,
    pub sha256: String,
    pub bytes: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub model_sha256: String,
    pub degree: u8,
    pub step: f32,
    pub support_sigma: f64,
    pub count: u64,
    pub shards: Vec<Shard>,
}
#[derive(Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub sha256: String,
}
struct Bucket {
    bytes: Vec<u8>,
    count: u32,
    min: [f64; 3],
    max: [f64; 3],
    last: u64,
}
struct Builder {
    store: disk_store::Store,
    p: Policy,
    buckets: BTreeMap<[i64; 3], Bucket>,
    shards: Vec<Shard>,
    bytes: u64,
    degree: Option<u8>,
    clock: u64,
}
impl Builder {
    fn flush(&mut self, key: [i64; 3]) -> Result<(), Error> {
        let b = self.buckets.remove(&key).ok_or(Error::Invalid)?;
        if self.shards.len() >= self.p.max_shards {
            return Err(Error::Limit);
        }
        let bytes = b.bytes.len() as u64;
        self.bytes = self.bytes.checked_add(bytes).ok_or(Error::Limit)?;
        if self.bytes > self.p.max_output_bytes {
            return Err(Error::Limit);
        }
        let (sha256, bytes) = self.store.put(&b.bytes).map_err(Error::Store)?;
        self.shards.push(Shard {
            bucket: key,
            min: b.min,
            max: b.max,
            count: b.count,
            sha256,
            bytes,
        });
        Ok(())
    }
    fn push(&mut self, s: gaussian::Splat, degree: u8, row: &[u8]) -> Result<(), Error> {
        if self.degree.is_some_and(|d| d != degree) {
            return Err(Error::Invalid);
        }
        self.degree = Some(degree);
        self.clock = self.clock.checked_add(1).ok_or(Error::Limit)?;
        let mut key = [0; 3];
        for i in 0..3 {
            let x = (s.center[i] / self.p.bucket_side).floor();
            if !x.is_finite() || x.abs() > 1e12 {
                return Err(Error::Limit);
            }
            key[i] = x as i64;
        }
        if !self.buckets.contains_key(&key) && self.buckets.len() >= self.p.active_buckets {
            let old = *self
                .buckets
                .iter()
                .min_by_key(|(_, b)| b.last)
                .ok_or(Error::Invalid)?
                .0;
            self.flush(old)?;
        }
        let r = self.p.support_sigma * s.scale.into_iter().fold(0., f64::max);
        let b = self.buckets.entry(key).or_insert_with(|| Bucket {
            bytes: Vec::new(),
            count: 0,
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
            last: 0,
        });
        for i in 0..3 {
            b.min[i] = b.min[i].min(s.center[i] - r);
            b.max[i] = b.max[i].max(s.center[i] + r);
        }
        if b.min.iter().chain(&b.max).any(|v| !v.is_finite()) {
            return Err(Error::Invalid);
        }
        codec::encode(row, degree, self.p.sh_step, &mut b.bytes).map_err(Error::Codec)?;
        b.count += 1;
        b.last = self.clock;
        if b.count >= self.p.shard_points {
            self.flush(key)?;
        }
        Ok(())
    }
}
fn digest(path: &Path, cap: u64, stop: &mut impl FnMut() -> bool) -> Result<String, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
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
            return Err(Error::Corrupt);
        }
        h.update(&b[..k]);
    }
    if n != m.len() {
        return Err(Error::Corrupt);
    }
    Ok(format!("{:x}", h.finalize()))
}
pub fn build(
    input: &Path,
    root: &Path,
    expected: &str,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Package, Error> {
    if !input.is_absolute()
        || !root.is_absolute()
        || root.exists()
        || !super::digest(expected)
        || !p.bucket_side.is_finite()
        || p.bucket_side <= 0.
        || !p.sh_step.is_finite()
        || p.sh_step <= 0.
        || !p.support_sigma.is_finite()
        || !(3. ..=8.).contains(&p.support_sigma)
        || !(1..=65536).contains(&p.shard_points)
        || !(1..=64).contains(&p.active_buckets)
        || !(1..=100000).contains(&p.max_shards)
    {
        return Err(Error::Invalid);
    }
    let work = p.active_buckets as u64 * u64::from(p.shard_points) * 280
        + p.max_shards as u64 * 1024
        + 32 * 1024 * 1024;
    if work > p.max_work_bytes {
        return Err(Error::Limit);
    }
    if digest(input, p.input.max_bytes, &mut stop)? != expected {
        return Err(Error::Corrupt);
    }
    fs::create_dir(root)?;
    let result = (|| {
        let store = disk_store::Store::open(root).map_err(Error::Store)?;
        let mut b = Builder {
            store,
            p,
            buckets: BTreeMap::new(),
            shards: Vec::new(),
            bytes: 0,
            degree: None,
            clock: 0,
        };
        let mut error = None;
        let q = gaussian::visit_raw(File::open(input)?, p.input, &mut stop, |s, d, row| match b
            .push(s, d, row)
        {
            Ok(()) => Ok(()),
            Err(e) => {
                error = Some(e);
                Err(gaussian::Error::Limit)
            }
        });
        if let Some(e) = error {
            return Err(e);
        }
        let q = q.map_err(Error::Ply)?;
        while let Some(&key) = b.buckets.keys().next() {
            if stop() {
                return Err(Error::Cancelled);
            }
            b.flush(key)?;
        }
        if digest(input, p.input.max_bytes, &mut stop)? != expected {
            return Err(Error::Corrupt);
        }
        let manifest = Manifest {
            version: 1,
            model_sha256: expected.into(),
            degree: q.degree,
            step: p.sh_step,
            support_sigma: p.support_sigma,
            count: q.count,
            shards: b.shards,
        };
        let bytes = serde_json::to_vec(&manifest).map_err(|_| Error::Invalid)?;
        if bytes.len() > 32 * 1024 * 1024
            || b.bytes
                .checked_add(bytes.len() as u64)
                .is_none_or(|v| v > p.max_output_bytes)
        {
            return Err(Error::Limit);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        if !disk_store::publish_new(root, "shards.json", &bytes).map_err(Error::Store)? {
            return Err(Error::Invalid);
        }
        Ok(Package {
            sha256: disk_store::hash(&bytes),
            manifest,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(root);
    }
    result
}
pub fn open(root: &Path, expected: &str) -> Result<Manifest, Error> {
    if !root.is_absolute() || !super::digest(expected) {
        return Err(Error::Invalid);
    }
    let p = root.join("shards.json");
    if !fs::symlink_metadata(&p)?.file_type().is_file() {
        return Err(Error::Invalid);
    }
    let b = disk_store::bounded_read(&p, 32 * 1024 * 1024).map_err(Error::Store)?;
    if disk_store::hash(&b) != expected {
        return Err(Error::Corrupt);
    }
    let m: Manifest = serde_json::from_slice(&b).map_err(|_| Error::Invalid)?;
    validate(&m)?;
    Ok(m)
}
pub(super) fn validate(m: &Manifest) -> Result<(), Error> {
    if m.version != 1
        || !super::digest(&m.model_sha256)
        || !m.step.is_finite()
        || m.step <= 0.
        || !m.support_sigma.is_finite()
        || !(3. ..=8.).contains(&m.support_sigma)
        || m.count == 0
        || m.count > 100_000_000
        || m.shards.is_empty()
        || m.shards.len() > 100_000
    {
        return Err(Error::Invalid);
    }
    let stride = codec::stride(m.degree).map_err(Error::Codec)? as u64;
    let mut count = 0u64;
    for s in &m.shards {
        if s.count == 0
            || s.count > 65536
            || s.bytes != u64::from(s.count) * stride
            || !super::digest(&s.sha256)
            || !(0..3).all(|i| s.min[i].is_finite() && s.max[i].is_finite() && s.min[i] <= s.max[i])
        {
            return Err(Error::Invalid);
        }
        count = count.checked_add(u64::from(s.count)).ok_or(Error::Limit)?;
    }
    if count != m.count {
        return Err(Error::Invalid);
    }
    Ok(())
}
#[derive(Debug, Clone, Copy)]
pub struct ViewPolicy {
    pub near: f64,
    pub far: f64,
    pub pad_px: f64,
    pub max_points: u64,
    pub max_shards: usize,
    pub max_decoded_bytes: u64,
    pub estimated_gpu_bytes: u64,
}
#[derive(Debug)]
pub struct Selection {
    pub ids: Vec<usize>,
    pub points: u64,
    pub decoded_bytes: u64,
    pub estimated_gpu_bytes: u64,
}
/// All intersecting support boxes or explicit budget failure. No silent loss.
/// GPU estimate includes parameter/temporary allowance, not a hard VRAM cap.
pub fn select(
    m: &Manifest,
    c: Camera,
    width: u32,
    height: u32,
    p: ViewPolicy,
    mut stop: impl FnMut() -> bool,
) -> Result<Selection, Error> {
    validate(m)?;
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || u64::from(width) * u64::from(height) > 4194304
    {
        return Err(Error::Limit);
    }
    let mut q = Selection {
        ids: Vec::new(),
        points: 0,
        decoded_bytes: 0,
        estimated_gpu_bytes: 0,
    };
    let stride = (14 + codec::coefficients(m.degree).map_err(Error::Codec)?) as u64 * 4;
    if p.max_points == 0
        || p.max_points > 500000
        || p.max_shards == 0
        || p.max_decoded_bytes == 0
        || p.estimated_gpu_bytes == 0
    {
        return Err(Error::Invalid);
    }
    for (i, s) in m.shards.iter().enumerate() {
        if i % 256 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if !frustum::visible(
            frustum::Bounds {
                min: s.min,
                max: s.max,
            },
            c,
            width,
            height,
            p.near,
            p.far,
            p.pad_px,
        )
        .map_err(|_| Error::Invalid)?
        {
            continue;
        }
        q.points = q
            .points
            .checked_add(u64::from(s.count))
            .ok_or(Error::Limit)?;
        q.decoded_bytes = q.points.checked_mul(stride).ok_or(Error::Limit)?;
        q.estimated_gpu_bytes = q
            .points
            .checked_mul(stride * 4 + 128)
            .and_then(|v| v.checked_add(u64::from(width) * u64::from(height) * 64))
            .ok_or(Error::Limit)?;
        if q.points > p.max_points
            || q.decoded_bytes > p.max_decoded_bytes
            || q.estimated_gpu_bytes > p.estimated_gpu_bytes
            || q.ids.len() >= p.max_shards
        {
            return Err(Error::Limit);
        }
        q.ids.push(i);
    }
    if q.ids.is_empty() {
        return Err(Error::Empty);
    }
    Ok(q)
}
/// Materialize a fresh selected-view PLY, verified shard by shard, using
/// bounded tile memory. The resulting digest can authorize a CUDA session.
/// Caller must keep the selected frustum fixed or reselect for a new camera.
pub fn materialize(
    root: &Path,
    manifest_sha: &str,
    c: Camera,
    width: u32,
    height: u32,
    p: ViewPolicy,
    output: &Path,
    mut stop: impl FnMut() -> bool,
) -> Result<(Selection, String), Error> {
    if !output.is_absolute() || output.exists() || output.starts_with(root) {
        return Err(Error::Invalid);
    }
    let m = open(root, manifest_sha)?;
    let q = select(&m, c, width, height, p, &mut stop)?;
    let parent = output.parent().ok_or(Error::Invalid)?;
    let tmp = parent.join(format!(".gs-view-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let store = disk_store::Store::open(root).map_err(Error::Store)?;
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let header = codec::ply_header(q.points, m.degree).map_err(Error::Codec)?;
        f.write_all(&header)?;
        let mut h = Sha256::new();
        h.update(&header);
        let stride = codec::stride(m.degree).map_err(Error::Codec)?;
        for &i in &q.ids {
            if stop() {
                return Err(Error::Cancelled);
            }
            let s = &m.shards[i];
            let path = store
                .verified_path(&s.sha256, s.bytes)
                .map_err(Error::Store)?;
            let b = disk_store::bounded_read(&path, s.bytes).map_err(Error::Store)?;
            if b.len() as u64 != s.bytes || disk_store::hash(&b) != s.sha256 {
                return Err(Error::Corrupt);
            }
            let mut decoded = Vec::with_capacity(248);
            for (j, row) in b.chunks_exact(stride).enumerate() {
                if j % 4096 == 0 && stop() {
                    return Err(Error::Cancelled);
                }
                decoded.clear();
                codec::decode(row, m.degree, m.step, &mut decoded).map_err(Error::Codec)?;
                f.write_all(&decoded)?;
                h.update(&decoded);
            }
        }
        f.sync_all()?;
        drop(f);
        if stop() {
            return Err(Error::Cancelled);
        }
        fs::hard_link(&tmp, output)?;
        Ok((q, format!("{:x}", h.finalize())))
    })();
    let _ = fs::remove_file(tmp);
    result
}

/// Experimental GPU bridge: materialize only the selected view, validate it
/// through the existing host and render one frame. Each call starts a new
/// session; no retained VRAM shard cache or cross-camera reuse.
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub enum GpuError {
    Shard(Error),
    Host(super::gaussian_session_host::Error),
}
#[cfg(target_os = "linux")]
pub fn render_gpu_view(
    root: &Path,
    manifest_sha: &str,
    c: Camera,
    width: u32,
    height: u32,
    p: ViewPolicy,
    staging: &Path,
    host: &super::gaussian_session_host::Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<(Selection, super::gaussian_session::Frame), GpuError> {
    // Reserve a private fresh staging directory; never accept an existing path.
    if !staging.is_absolute()
        || staging.starts_with(root)
        || p.max_points > host.model.max_points
        || p.max_decoded_bytes > host.model.max_bytes
    {
        return Err(GpuError::Shard(Error::Invalid));
    }
    fs::create_dir(staging).map_err(|e| GpuError::Shard(Error::Io(e)))?;
    let result = (|| {
        let path = staging.join("view.ply");
        let (q, sha) = materialize(root, manifest_sha, c, width, height, p, &path, &mut stop)
            .map_err(GpuError::Shard)?;
        let mut session = super::gaussian_session_host::Host::open(&path, &sha, host, &mut stop)
            .map_err(GpuError::Host)?;
        let frame = session
            .render(c, width, height, &mut stop)
            .map_err(GpuError::Host)?;
        session.close();
        Ok((q, frame))
    })();
    let _ = fs::remove_dir_all(staging);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spatial_view_only_materializes_visible_shard() {
        let dir = std::env::temp_dir().join(format!("ovg-shards-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let mut b = codec::ply_header(2, 0).unwrap();
        for x in [0f32, 100.] {
            let mut f = [0f32; 17];
            f[0] = x;
            f[2] = 10.;
            f[10] = -3.;
            f[11] = -3.;
            f[12] = -3.;
            f[13] = 1.;
            for v in f {
                b.extend(v.to_le_bytes());
            }
        }
        let input = dir.join("input.ply");
        fs::write(&input, &b).unwrap();
        let p = Policy {
            input: gaussian::Policy {
                max_points: 2,
                max_bytes: 4096,
                max_abs_coordinate: 1000.,
                max_scale: 1.,
                max_abs_sh: 10.,
            },
            bucket_side: 10.,
            sh_step: 0.001,
            support_sigma: 4.,
            shard_points: 1,
            active_buckets: 1,
            max_shards: 4,
            max_work_bytes: 64 << 20,
            max_output_bytes: 1 << 20,
        };
        let root = dir.join("package");
        let pack = build(&input, &root, &disk_store::hash(&b), p, || false).unwrap();
        assert_eq!(pack.manifest.shards.len(), 2);
        let c = Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 100.,
            fy: 100.,
            cx: 50.,
            cy: 50.,
        };
        let vp = ViewPolicy {
            near: 0.1,
            far: 100.,
            pad_px: 2.,
            max_points: 2,
            max_shards: 4,
            max_decoded_bytes: 4096,
            estimated_gpu_bytes: 1 << 20,
        };
        let out = dir.join("view.ply");
        let (q, sha) = materialize(&root, &pack.sha256, c, 100, 100, vp, &out, || false).unwrap();
        assert_eq!(q.points, 1);
        assert_eq!(digest(&out, 4096, &mut || false).unwrap(), sha);
        assert_eq!(
            gaussian::visit(File::open(out).unwrap(), p.input, || false, |_| Ok(()))
                .unwrap()
                .count,
            1
        );
        let _ = fs::remove_dir_all(dir);
    }
}
