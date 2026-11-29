//! Bounded out-of-core voxel fusion in a common trusted coordinate frame.
//! All points in one voxel go to the same disk partition. Output is an XYZ/RGB
//! centroid per voxel, not an exact radius deduplicator or survey adjustment.
use super::{disk_store, fused_ply};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Corrupt,
    Cloud(fused_ply::Error),
    Io(std::io::Error),
    Store(disk_store::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone)]
pub struct Input {
    pub cluster: u32,
    pub frame_sha256: String,
    pub sha256: String,
    pub bytes: u64,
    pub path: PathBuf,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub cloud: fused_ply::Policy,
    pub voxel: f64,
    pub origin: [f64; 3],
    pub partitions: u32,
    pub open_files: usize,
    pub max_voxels_per_partition: usize,
    pub max_work_bytes: u64,
    pub max_scratch_bytes: u64,
    pub max_output_bytes: u64,
    pub max_input_points: u64,
}
#[derive(Debug)]
pub struct Receipt {
    pub frame_sha256: String,
    pub sha256: String,
    pub input_points: u64,
    pub output_points: u64,
    pub bytes: u64,
}
struct HashRead<R> {
    inner: R,
    hash: Sha256,
    bytes: u64,
}
impl<R: Read> Read for HashRead<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(b)?;
        self.hash.update(&b[..n]);
        self.bytes += n as u64;
        Ok(n)
    }
}
fn cell(x: [f64; 3], p: Policy) -> Result<[i64; 3], Error> {
    let mut k = [0; 3];
    for i in 0..3 {
        let q = ((x[i] - p.origin[i]) / p.voxel).floor();
        if !q.is_finite() || q.abs() > 1e12 {
            return Err(Error::Limit);
        }
        k[i] = q as i64;
    }
    Ok(k)
}
fn partition(k: [i64; 3], n: u32) -> u32 {
    let mut h = 0xcbf29ce484222325u64;
    for v in k {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    (h % u64::from(n)) as u32
}
fn name(i: u32) -> String {
    format!("part-{i:05}.bin")
}
struct Buckets<'a> {
    root: &'a Path,
    files: BTreeMap<u32, BufWriter<File>>,
    order: VecDeque<u32>,
    cap: usize,
}
impl Buckets<'_> {
    fn write(&mut self, i: u32, x: [f64; 3], rgb: [u8; 3]) -> std::io::Result<()> {
        if !self.files.contains_key(&i) {
            if self.files.len() == self.cap {
                if let Some(old) = self.order.pop_front() {
                    if let Some(mut f) = self.files.remove(&old) {
                        f.flush()?;
                    }
                }
            }
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.root.join(name(i)))?;
            self.files.insert(i, BufWriter::with_capacity(65536, f));
        }
        self.order.retain(|v| *v != i);
        self.order.push_back(i);
        let f = self.files.get_mut(&i).unwrap();
        for v in x {
            f.write_all(&(v as f32).to_le_bytes())?;
        }
        f.write_all(&rgb)
    }
    fn finish(mut self) -> std::io::Result<()> {
        for f in self.files.values_mut() {
            f.flush()?;
        }
        Ok(())
    }
}
#[derive(Default)]
struct Acc {
    sum: [f64; 3],
    rgb: [u64; 3],
    n: u64,
}
fn header(n: u64) -> Vec<u8> {
    format!("ply\nformat binary_little_endian 1.0\nelement vertex {n}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n").into_bytes()
}
/// Trusted caller supplies exact cluster inventory and common frame identity
/// (digest of shared registered model / transform). No coordinates are transformed.
/// Digest is a provenance binding, not independent evidence of alignment quality.
/// Fresh private scratch directory; actual filesystem quota is host-enforced.
pub fn fuse(
    inputs: &[Input],
    expected_clusters: &[u32],
    frame: &str,
    scratch: &Path,
    output: &Path,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    if !super::digest(frame)
        || inputs.is_empty()
        || inputs.len() > 100000
        || expected_clusters.len() != inputs.len()
        || !scratch.is_absolute()
        || !output.is_absolute()
        || scratch.exists()
        || output.exists()
        || output.starts_with(scratch)
        || !p.voxel.is_finite()
        || p.voxel <= 0.
        || !p.origin.iter().all(|v| v.is_finite())
        || !(1..=4096).contains(&p.partitions)
        || !(1..=64).contains(&p.open_files)
        || p.max_voxels_per_partition == 0
        || p.max_voxels_per_partition > 10_000_000
        || p.max_input_points == 0
        || p.max_input_points > 1_000_000_000
        || p.max_output_bytes < 256
    {
        return Err(Error::Invalid);
    }
    // Conservative accounting for BTreeMap nodes and read/write buffers.
    let work = p.max_voxels_per_partition as u64 * 256 + p.open_files as u64 * 65536 + 1024 * 1024;
    if work > p.max_work_bytes {
        return Err(Error::Limit);
    }
    let expected: BTreeSet<_> = expected_clusters.iter().copied().collect();
    let actual: BTreeSet<_> = inputs.iter().map(|i| i.cluster).collect();
    if expected.len() != inputs.len() || actual != expected {
        return Err(Error::Invalid);
    }
    let mut paths = BTreeSet::new();
    for i in inputs {
        if i.frame_sha256 != frame
            || !super::digest(&i.sha256)
            || !i.path.is_absolute()
            || i.path.starts_with(scratch)
            || i.bytes == 0
            || i.bytes > p.cloud.max_bytes
            || !paths.insert(i.path.clone())
        {
            return Err(Error::Invalid);
        }
        let m = fs::symlink_metadata(&i.path)?;
        if !m.file_type().is_file() || m.len() != i.bytes {
            return Err(Error::Corrupt);
        }
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    fs::create_dir(scratch)?;
    let parent = output.parent().ok_or(Error::Invalid)?;
    let temp = parent.join(format!(".fusion-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut buckets = Buckets {
            root: scratch,
            files: BTreeMap::new(),
            order: VecDeque::new(),
            cap: p.open_files,
        };
        let mut count = 0u64;
        let mut order: Vec<_> = inputs.iter().collect();
        order.sort_by_key(|i| i.cluster);
        for i in order {
            if stop() {
                return Err(Error::Cancelled);
            }
            let mut reader = HashRead {
                inner: File::open(&i.path)?,
                hash: Sha256::new(),
                bytes: 0,
            };
            let mut fault = None;
            let result = fused_ply::visit_rgb(&mut reader, p.cloud, &mut stop, |xyz, rgb| {
                count += 1;
                // 15 bytes staged per point, 15 bytes maximum reduced spool per
                // point; final output duplicates the spool before atomic publication.
                if count > p.max_input_points
                    || count
                        .checked_mul(45)
                        .and_then(|v| v.checked_add(4096))
                        .is_none_or(|v| v > p.max_scratch_bytes)
                {
                    return Err(fused_ply::Error::Limit);
                }
                let k = match cell(xyz, p) {
                    Ok(k) => k,
                    Err(e) => {
                        fault = Some(e);
                        return Err(fused_ply::Error::Limit);
                    }
                };
                buckets
                    .write(partition(k, p.partitions), xyz, rgb)
                    .map_err(fused_ply::Error::Io)
            });
            if let Some(e) = fault {
                return Err(e);
            }
            result.map_err(|e| {
                if matches!(e, fused_ply::Error::Cancelled) {
                    Error::Cancelled
                } else {
                    Error::Cloud(e)
                }
            })?;
            if reader.bytes != i.bytes || format!("{:x}", reader.hash.finalize()) != i.sha256 {
                return Err(Error::Corrupt);
            }
        }
        buckets.finish()?;
        let spool = scratch.join("reduced.bin");
        let mut rows = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&spool)?,
        );
        let (mut emitted, mut seen) = (0u64, 0u64);
        for id in 0..p.partitions {
            if stop() {
                return Err(Error::Cancelled);
            }
            let path = scratch.join(name(id));
            let m = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            if !m.file_type().is_file() || m.len() % 15 != 0 {
                return Err(Error::Corrupt);
            }
            let mut reader = BufReader::new(File::open(&path)?);
            let mut map = BTreeMap::<[i64; 3], Acc>::new();
            let mut row = [0u8; 15];
            for j in 0..m.len() / 15 {
                if j % 4096 == 0 && stop() {
                    return Err(Error::Cancelled);
                }
                reader.read_exact(&mut row)?;
                seen += 1;
                let xyz = std::array::from_fn(|k| {
                    f64::from(f32::from_le_bytes(
                        row[k * 4..k * 4 + 4].try_into().unwrap(),
                    ))
                });
                let k = cell(xyz, p)?;
                if partition(k, p.partitions) != id {
                    return Err(Error::Corrupt);
                }
                if !map.contains_key(&k) && map.len() >= p.max_voxels_per_partition {
                    return Err(Error::Limit);
                }
                let a = map.entry(k).or_default();
                a.n += 1;
                for k in 0..3 {
                    a.sum[k] += xyz[k];
                    a.rgb[k] += u64::from(row[12 + k]);
                }
            }
            drop(reader);
            fs::remove_file(path)?;
            for (j, a) in map.into_values().enumerate() {
                if j % 4096 == 0 && stop() {
                    return Err(Error::Cancelled);
                }
                emitted += 1;
                if emitted
                    .checked_mul(15)
                    .and_then(|v| v.checked_add(256))
                    .is_none_or(|v| v > p.max_output_bytes)
                {
                    return Err(Error::Limit);
                }
                for v in a.sum {
                    let q = (v / a.n as f64) as f32;
                    if !q.is_finite() {
                        return Err(Error::Invalid);
                    }
                    rows.write_all(&q.to_le_bytes())?;
                }
                let rgb = a.rgb.map(|v| ((v + a.n / 2) / a.n) as u8);
                rows.write_all(&rgb)?;
            }
        }
        if seen != count || emitted == 0 || emitted > count {
            return Err(Error::Corrupt);
        }
        rows.flush()?;
        drop(rows);
        let h = header(emitted);
        let bytes = h.len() as u64 + 15 * emitted;
        if bytes > p.max_output_bytes {
            return Err(Error::Limit);
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let mut hash = Sha256::new();
        out.write_all(&h)?;
        hash.update(&h);
        let mut f = File::open(spool)?;
        let mut b = [0u8; 65536];
        let mut copied = 0u64;
        loop {
            if stop() {
                return Err(Error::Cancelled);
            }
            let n = f.read(&mut b)?;
            if n == 0 {
                break;
            }
            copied += n as u64;
            out.write_all(&b[..n])?;
            hash.update(&b[..n]);
        }
        if copied != 15 * emitted {
            return Err(Error::Corrupt);
        }
        out.sync_all()?;
        drop(out);
        if stop() {
            return Err(Error::Cancelled);
        }
        fs::hard_link(&temp, output)?;
        disk_store::sync_dir(parent).map_err(Error::Store)?;
        Ok(Receipt {
            frame_sha256: frame.into(),
            sha256: format!("{:x}", hash.finalize()),
            input_points: count,
            output_points: emitted,
            bytes,
        })
    })();
    let _ = fs::remove_file(temp);
    let _ = fs::remove_dir_all(scratch);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merges_cross_cluster_voxels_and_preserves_rgb() {
        let root = std::env::temp_dir().join(format!("ovg-fusion-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let frame = "a".repeat(64);
        let mut inputs = Vec::new();
        for (i, x) in [0.1f32, 0.3].into_iter().enumerate() {
            let mut b = header(2);
            for xyz in [[x, 0., 0.], [2. + i as f32, 0., 0.]] {
                for v in xyz {
                    b.extend(v.to_le_bytes());
                }
                b.extend([i as u8 * 100, 20, 30]);
            }
            let path = root.join(format!("{i}.ply"));
            fs::write(&path, &b).unwrap();
            inputs.push(Input {
                cluster: i as u32,
                frame_sha256: frame.clone(),
                sha256: disk_store::hash(&b),
                bytes: b.len() as u64,
                path,
            });
        }
        let p = Policy {
            cloud: fused_ply::Policy {
                max_points: 10,
                max_bytes: 4096,
                max_abs_coordinate: 100.,
            },
            voxel: 1.,
            origin: [0.; 3],
            partitions: 4,
            open_files: 1,
            max_voxels_per_partition: 10,
            max_work_bytes: 2 << 20,
            max_scratch_bytes: 8192,
            max_output_bytes: 4096,
            max_input_points: 10,
        };
        let out = root.join("out.ply");
        let q = fuse(
            &inputs,
            &[0, 1],
            &frame,
            &root.join("scratch"),
            &out,
            p,
            || false,
        )
        .unwrap();
        assert_eq!((q.input_points, q.output_points), (4, 3));
        let mut found = false;
        fused_ply::visit_rgb(
            File::open(&out).unwrap(),
            p.cloud,
            || false,
            |xyz, rgb| {
                if xyz[0] < 1. {
                    assert!((xyz[0] - 0.2).abs() < 1e-6);
                    assert_eq!(rgb, [50, 20, 30]);
                    found = true;
                }
                Ok(())
            },
        )
        .unwrap();
        assert!(found);
        assert_eq!(disk_store::hash(&fs::read(out).unwrap()), q.sha256);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn negative_cells_and_partition_identity() {
        let p = Policy {
            cloud: fused_ply::Policy {
                max_points: 10,
                max_bytes: 4096,
                max_abs_coordinate: 100.,
            },
            voxel: 1.,
            origin: [0.; 3],
            partitions: 4,
            open_files: 1,
            max_voxels_per_partition: 10,
            max_work_bytes: 2 << 20,
            max_scratch_bytes: 8192,
            max_output_bytes: 4096,
            max_input_points: 10,
        };
        let a = cell([-0.1, 0., 0.], p).unwrap();
        let b = cell([-0.9, 0., 0.], p).unwrap();
        assert_eq!(a, [-1, 0, 0]);
        assert_eq!(a, b);
        assert_eq!(partition(a, 4), partition(b, 4));
    }
}
