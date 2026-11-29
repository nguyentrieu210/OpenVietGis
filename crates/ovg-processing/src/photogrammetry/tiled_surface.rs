//! Out-of-core point-to-raster reduction via bounded tile buckets.
//! Produces a contiguous raw raster compatible with the existing ortho pipeline.
//! Host must supply a private scratch volume and independently enforced quota.
use super::{cloud_dsm, colmap_model::Alignment, fused_ply, ortho::Grid};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Coverage,
    Cloud(fused_ply::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Dsm,
    LowerEnvelope,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub cloud: cloud_dsm::Policy,
    pub tile_side: u32,
    pub max_cells: u64,
    pub max_tiles: u32,
    pub scratch_bytes: u64,
    pub open_buckets: usize,
    pub product: Product,
}
struct Buckets<'a> {
    root: &'a Path,
    files: BTreeMap<u32, BufWriter<File>>,
    order: VecDeque<u32>,
    limit: usize,
}
fn name(id: u32) -> String {
    format!("bucket-{id:08}.bin")
}
impl Buckets<'_> {
    fn push(&mut self, id: u32, index: u32, z: f32) -> std::io::Result<()> {
        if !self.files.contains_key(&id) {
            if self.files.len() == self.limit {
                let old = self.order.pop_front().expect("nonempty LRU");
                if let Some(mut f) = self.files.remove(&old) {
                    f.flush()?;
                }
            }
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.root.join(name(id)))?;
            self.files.insert(id, BufWriter::with_capacity(65536, f));
        }
        self.order.retain(|v| *v != id);
        self.order.push_back(id);
        let f = self.files.get_mut(&id).expect("opened bucket");
        f.write_all(&index.to_le_bytes())?;
        f.write_all(&z.to_le_bytes())
    }
    fn finish(mut self) -> std::io::Result<()> {
        for f in self.files.values_mut() {
            f.flush()?;
        }
        Ok(())
    }
}
/// Stage and reduce one tile at a time. No full point cloud or full grid in RAM.
/// LowerEnvelope is an intermediate raster, NOT a classified DTM.
pub fn build(
    reader: impl Read,
    scratch: &Path,
    output: &Path,
    g: Grid,
    a: Alignment,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<cloud_dsm::Receipt, Error> {
    let q = p.cloud;
    if !scratch.is_absolute()
        || !output.is_absolute()
        || scratch.exists()
        || output.exists()
        || output.starts_with(scratch)
        || g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !cloud_dsm::valid_alignment(a)
        || !(32..=1024).contains(&p.tile_side)
        || p.open_buckets == 0
        || p.open_buckets > 64
        || q.min_points == 0
        || !q.min_coverage.is_finite()
        || q.min_coverage <= 0.
        || q.min_coverage > 1.
        || !q.min_z.is_finite()
        || !q.max_z.is_finite()
        || q.min_z >= q.max_z
        || q.min_z < -(f32::MAX as f64)
        || q.max_z > f32::MAX as f64
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(g.width) * u64::from(g.height);
    let bytes = n.checked_mul(4).ok_or(Error::Limit)?;
    let nx = g.width.div_ceil(p.tile_side);
    let ny = g.height.div_ceil(p.tile_side);
    let count = nx.checked_mul(ny).ok_or(Error::Limit)?;
    let work = u64::from(p.tile_side).pow(2) * 12 + p.open_buckets as u64 * 65536 + 512 * 1024;
    if n > p.max_cells
        || n > 1_000_000_000
        || count > p.max_tiles
        || count > 100_000
        || work > q.max_work_bytes
        || bytes > p.scratch_bytes
    {
        return Err(Error::Limit);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    fs::create_dir(scratch)?;
    let parent = output.parent().ok_or(Error::Invalid)?;
    let temp = parent.join(format!(".surface-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut buckets = Buckets {
            root: scratch,
            files: BTreeMap::new(),
            order: VecDeque::new(),
            limit: p.open_buckets,
        };
        let mut inside = 0u64;
        let summary = fused_ply::visit(reader, q.cloud, &mut stop, |xyz| {
            let v: [f64; 3] = std::array::from_fn(|i| {
                a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * xyz[j]).sum::<f64>()
            });
            if !v.iter().all(|x| x.is_finite()) {
                return Err(fused_ply::Error::Invalid);
            }
            let x = (v[0] - g.origin_x) / g.gsd;
            let y = (g.origin_y - v[1]) / g.gsd;
            if x < 0. || y < 0. || x >= f64::from(g.width) || y >= f64::from(g.height) {
                return Ok(());
            }
            if v[2] < q.min_z || v[2] > q.max_z {
                return Err(fused_ply::Error::Invalid);
            }
            inside = inside.checked_add(1).ok_or(fused_ply::Error::Limit)?;
            if inside
                .checked_mul(8)
                .and_then(|v| v.checked_add(bytes))
                .is_none_or(|v| v > p.scratch_bytes)
            {
                return Err(fused_ply::Error::Limit);
            }
            let (x, y) = (x.floor() as u32, y.floor() as u32);
            let id = y / p.tile_side * nx + x / p.tile_side;
            let index = y % p.tile_side * p.tile_side + x % p.tile_side;
            buckets
                .push(id, index, v[2] as f32)
                .map_err(fused_ply::Error::Io)
        })
        .map_err(|e| {
            if matches!(e, fused_ply::Error::Cancelled) {
                Error::Cancelled
            } else {
                Error::Cloud(e)
            }
        })?;
        buckets.finish()?;
        let mut out = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temp)?;
        out.set_len(bytes)?;
        let (mut covered, mut min_z, mut max_z) = (0u64, f32::INFINITY, f32::NEG_INFINITY);
        let size = (p.tile_side * p.tile_side) as usize;
        let mut z = vec![f32::NAN; size];
        let mut counts = vec![0u32; size];
        let mut row = Vec::with_capacity(p.tile_side as usize * 4);
        for id in 0..count {
            if stop() {
                return Err(Error::Cancelled);
            }
            z.fill(f32::NAN);
            counts.fill(0);
            let (x, y) = (id % nx * p.tile_side, id / nx * p.tile_side);
            let w = p.tile_side.min(g.width - x);
            let h = p.tile_side.min(g.height - y);
            let path = scratch.join(name(id));
            match fs::symlink_metadata(&path) {
                Ok(m) => {
                    if !m.file_type().is_file() || m.len() % 8 != 0 {
                        return Err(Error::Invalid);
                    }
                    let mut input = BufReader::new(File::open(&path)?);
                    let mut b = [0; 8];
                    for j in 0..m.len() / 8 {
                        if j % 4096 == 0 && stop() {
                            return Err(Error::Cancelled);
                        }
                        input.read_exact(&mut b)?;
                        let i = u32::from_le_bytes(b[..4].try_into().unwrap());
                        let v = f32::from_le_bytes(b[4..].try_into().unwrap());
                        if i / p.tile_side >= h || i % p.tile_side >= w || !v.is_finite() {
                            return Err(Error::Invalid);
                        }
                        let i = i as usize;
                        counts[i] = counts[i].checked_add(1).ok_or(Error::Limit)?;
                        if z[i].is_nan()
                            || match p.product {
                                Product::Dsm => v > z[i],
                                Product::LowerEnvelope => v < z[i],
                            }
                        {
                            z[i] = v;
                        }
                    }
                    drop(input);
                    fs::remove_file(path)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::Io(e)),
            }
            for iy in 0..h {
                row.clear();
                for ix in 0..w {
                    let i = (iy * p.tile_side + ix) as usize;
                    let v = if counts[i] >= q.min_points {
                        z[i]
                    } else {
                        f32::NAN
                    };
                    if v.is_finite() {
                        covered += 1;
                        min_z = min_z.min(v);
                        max_z = max_z.max(v);
                    }
                    row.extend(v.to_le_bytes());
                }
                out.seek(SeekFrom::Start(
                    (u64::from(y + iy) * u64::from(g.width) + u64::from(x)) * 4,
                ))?;
                out.write_all(&row)?;
            }
        }
        if covered == 0 || (covered as f64) / (n as f64) < q.min_coverage {
            return Err(Error::Coverage);
        }
        out.sync_all()?;
        out.seek(SeekFrom::Start(0))?;
        let mut hash = Sha256::new();
        let mut buf = [0; 65536];
        let mut done = 0u64;
        loop {
            if stop() {
                return Err(Error::Cancelled);
            }
            let k = out.read(&mut buf)?;
            if k == 0 {
                break;
            }
            done += k as u64;
            hash.update(&buf[..k]);
        }
        if done != bytes {
            return Err(Error::Invalid);
        }
        drop(out);
        if stop() {
            return Err(Error::Cancelled);
        }
        fs::hard_link(&temp, output)?;
        Ok(cloud_dsm::Receipt {
            sha256: format!("{:x}", hash.finalize()),
            points: summary.count,
            inside,
            cells: n,
            covered,
            min_z,
            max_z,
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
    fn crosses_tile_boundary_and_preserves_nodata() {
        let root = std::env::temp_dir().join(format!("ovg-tiled-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let mut ply=b"ply\nformat binary_little_endian 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n".to_vec();
        for xyz in [[0.5f32, 1.5, 3.], [32.5, 1.5, 7.], [0.5, 1.5, 5.]] {
            for v in xyz {
                ply.extend(v.to_le_bytes());
            }
            ply.extend([0, 0, 0]);
        }
        let a = Alignment {
            scale: 1.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset: [0.; 3],
        };
        let g = Grid {
            origin_x: 0.,
            origin_y: 2.,
            gsd: 1.,
            width: 33,
            height: 2,
        };
        let p = Policy {
            cloud: cloud_dsm::Policy {
                cloud: fused_ply::Policy {
                    max_points: 10,
                    max_bytes: 4096,
                    max_abs_coordinate: 100.,
                },
                min_points: 1,
                min_coverage: 0.01,
                max_work_bytes: 2 << 20,
                min_z: 0.,
                max_z: 100.,
            },
            tile_side: 32,
            max_cells: 100,
            max_tiles: 4,
            scratch_bytes: 4096,
            open_buckets: 1,
            product: Product::Dsm,
        };
        let out = root.join("dem.raw");
        let receipt = build(ply.as_slice(), &root.join("scratch"), &out, g, a, p, || {
            false
        })
        .unwrap();
        assert_eq!(receipt.covered, 2);
        let b = fs::read(out).unwrap();
        let v: Vec<_> = b
            .chunks_exact(4)
            .map(|q| f32::from_le_bytes(q.try_into().unwrap()))
            .collect();
        assert_eq!(v[0], 5.);
        assert_eq!(v[32], 7.);
        assert!(v[1].is_nan());
        assert!(!root.join("scratch").exists());
        let _ = fs::remove_dir_all(root);
    }
}
