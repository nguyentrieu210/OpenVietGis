//! Verified COLMAP geometric depth source for metric TSDF block fusion.
//! Exact raster/calibration dimensions required: no implicit resampling.
//! Trusted caller binds the depth manifest to a qualified registered model.
use super::{
    colmap_model::{self, Alignment, View},
    dense_io::DepthReader,
    ortho::Camera,
    tiles::Window,
    tsdf_blocks as blocks,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Debug, Clone)]
pub struct DepthInput {
    pub view: View,
    pub sha256: String,
    pub bytes: u64,
}
struct Entry {
    path: PathBuf,
    camera: Camera,
    width: u32,
    height: u32,
    sha256: String,
    bytes: u64,
}
pub struct Source<'a> {
    entries: Vec<Entry>,
    scale: f64,
    cancel: &'a AtomicBool,
    pub identity: String,
}
fn hash(path: &Path, bytes: u64, cancel: &AtomicBool) -> Result<String, blocks::Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() != bytes {
        return Err(blocks::Error::Source);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    let mut n = 0u64;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(blocks::Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > bytes {
            return Err(blocks::Error::Source);
        }
        h.update(&b[..k]);
    }
    if n != bytes {
        return Err(blocks::Error::Source);
    }
    Ok(format!("{:x}", h.finalize()))
}
impl<'a> Source<'a> {
    /// root contains COLMAP NAME.geometric.bin files, in a private snapshot.
    /// No caller-chosen nested paths or photometric/geometric substitution.
    pub fn open(
        root: &Path,
        model_sha: &str,
        inputs: &[DepthInput],
        alignment: Alignment,
        max_total_bytes: u64,
        cancel: &'a AtomicBool,
    ) -> Result<Self, blocks::Error> {
        if !root.is_absolute()
            || !fs::symlink_metadata(root)?.file_type().is_dir()
            || !super::digest(model_sha)
            || inputs.is_empty()
            || inputs.len() > 4096
            || !alignment.scale.is_finite()
            || alignment.scale <= 0.
            || max_total_bytes == 0
        {
            return Err(blocks::Error::Invalid);
        }
        let mut h = Sha256::new();
        h.update(b"ovg-tsdf-source-v1\0");
        h.update(model_sha.as_bytes());
        h.update(alignment.scale.to_le_bytes());
        for x in alignment
            .rotation
            .iter()
            .flatten()
            .chain(alignment.offset.iter())
        {
            h.update(x.to_le_bytes());
        }
        let mut ordered: Vec<_> = inputs.iter().collect();
        ordered.sort_by_key(|i| i.view.id);
        let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
        let mut total = 0u64;
        let mut entries = Vec::new();
        for i in ordered {
            let v = &i.view;
            if !colmap_model::safe_name(&v.name)
                || !ids.insert(v.id)
                || !names.insert(&v.name)
                || !super::digest(&i.sha256)
                || v.width == 0
                || v.height == 0
                || i.bytes == 0
                || i.bytes > 400_000_064
            {
                return Err(blocks::Error::Invalid);
            }
            total = total.checked_add(i.bytes).ok_or(blocks::Error::Limit)?;
            if total > max_total_bytes {
                return Err(blocks::Error::Limit);
            }
            let path = root.join(format!("{}.geometric.bin", v.name));
            if hash(&path, i.bytes, cancel)? != i.sha256 {
                return Err(blocks::Error::Source);
            }
            let d = DepthReader::open(File::open(&path)?, 100_000_000)
                .map_err(|_| blocks::Error::Source)?;
            let header = d.header();
            if header.width != v.width || header.height != v.height {
                return Err(blocks::Error::Source);
            }
            let camera = colmap_model::align(v, alignment).map_err(|_| blocks::Error::Invalid)?;
            h.update(v.id.to_le_bytes());
            h.update((v.name.len() as u32).to_le_bytes());
            h.update(v.name.as_bytes());
            h.update(v.width.to_le_bytes());
            h.update(v.height.to_le_bytes());
            h.update(i.bytes.to_le_bytes());
            h.update(i.sha256.as_bytes());
            for x in camera
                .world_to_camera
                .iter()
                .flatten()
                .chain(camera.center.iter())
                .chain([camera.fx, camera.fy, camera.cx, camera.cy].iter())
            {
                h.update(x.to_le_bytes());
            }
            entries.push(Entry {
                path,
                camera,
                width: v.width,
                height: v.height,
                sha256: i.sha256.clone(),
                bytes: i.bytes,
            });
        }
        Ok(Self {
            entries,
            scale: alignment.scale,
            cancel,
            identity: format!("{:x}", h.finalize()),
        })
    }
}
impl blocks::Source for Source<'_> {
    fn count(&self) -> usize {
        self.entries.len()
    }
    fn read(&mut self, index: usize, max_bytes: u64) -> Result<blocks::View, blocks::Error> {
        let e = self.entries.get(index).ok_or(blocks::Error::Invalid)?;
        let pixels = u64::from(e.width) * u64::from(e.height);
        let work = pixels
            .checked_mul(4)
            .and_then(|n| n.checked_add(u64::from(e.width) * 4 + 131072))
            .ok_or(blocks::Error::Limit)?;
        if work > max_bytes {
            return Err(blocks::Error::Limit);
        }
        if hash(&e.path, e.bytes, self.cancel)? != e.sha256 {
            return Err(blocks::Error::Source);
        }
        let mut d =
            DepthReader::open(File::open(&e.path)?, pixels).map_err(|_| blocks::Error::Source)?;
        let h = d.header();
        if h.width != e.width || h.height != e.height {
            return Err(blocks::Error::Source);
        }
        let mut depth = d
            .window(
                Window {
                    x: 0,
                    y: 0,
                    width: e.width,
                    height: e.height,
                },
                max_bytes,
            )
            .map_err(|_| blocks::Error::Source)?;
        // Similarity scales camera-Z distances as well as camera centers.
        for (i, z) in depth.iter_mut().enumerate() {
            if i % 4096 == 0 && self.cancel.load(Ordering::Acquire) {
                return Err(blocks::Error::Cancelled);
            }
            if !z.is_finite() || *z <= 0. {
                *z = f32::NAN;
                continue;
            }
            let metric = f64::from(*z) * self.scale;
            if !metric.is_finite() || metric > f64::from(f32::MAX) {
                return Err(blocks::Error::Invalid);
            }
            *z = metric as f32;
            if *z <= 0. {
                return Err(blocks::Error::Invalid);
            }
        }
        if hash(&e.path, e.bytes, self.cancel)? != e.sha256 {
            return Err(blocks::Error::Source);
        }
        Ok(blocks::View {
            camera: e.camera,
            width: e.width,
            height: e.height,
            depth,
            confidence: None,
        })
    }
}
/// Explicit metric bounding box to conservative block inventory; no inferred
/// active region or coverage claim. Negative block indices supported.
pub fn blocks_for_bounds(
    origin: [f64; 3],
    spacing: f64,
    cells: u32,
    min: [f64; 3],
    max: [f64; 3],
    cap: usize,
) -> Result<Vec<[i32; 3]>, blocks::Error> {
    if !(2..=128).contains(&cells)
        || cap == 0
        || cap > 100000
        || !spacing.is_finite()
        || spacing <= 0.
        || !origin
            .iter()
            .chain(min.iter())
            .chain(max.iter())
            .all(|v| v.is_finite())
        || (0..3).any(|i| min[i] > max[i])
    {
        return Err(blocks::Error::Invalid);
    }
    let side = spacing * f64::from(cells);
    if !side.is_finite() || side <= 0. {
        return Err(blocks::Error::Invalid);
    }
    let mut lo = [0i32; 3];
    let mut hi = [0i32; 3];
    let mut count = 1u64;
    for i in 0..3 {
        let a = ((min[i] - origin[i]) / side).floor();
        let b = ((max[i] - origin[i]) / side).floor();
        if !a.is_finite() || !b.is_finite() || a.abs() > 1e6 || b.abs() > 1e6 || b < a {
            return Err(blocks::Error::Limit);
        }
        lo[i] = a as i32;
        hi[i] = b as i32;
        count = count
            .checked_mul((i64::from(hi[i]) - i64::from(lo[i]) + 1) as u64)
            .ok_or(blocks::Error::Limit)?;
    }
    if count > cap as u64 {
        return Err(blocks::Error::Limit);
    }
    let mut out = Vec::with_capacity(count as usize);
    for z in lo[2]..=hi[2] {
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                out.push([x, y, z]);
            }
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::blocks::Source as _;
    use super::*;
    #[test]
    fn depth_scale_and_digest() {
        let root = std::env::temp_dir().join(format!("ovg-depth-source-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let mut b = b"2&2&1&".to_vec();
        for z in [2f32, 3., 0., 4.] {
            b.extend(z.to_le_bytes());
        }
        let path = root.join("a.jpg.geometric.bin");
        fs::write(&path, &b).unwrap();
        let view = View {
            id: 1,
            name: "a.jpg".into(),
            width: 2,
            height: 2,
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                center: [1., 0., 0.],
                fx: 1.,
                fy: 1.,
                cx: 0.,
                cy: 0.,
            },
        };
        let input = DepthInput {
            view,
            sha256: super::super::disk_store::hash(&b),
            bytes: b.len() as u64,
        };
        let a = Alignment {
            scale: 2.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset: [10., 0., 0.],
        };
        let cancel = AtomicBool::new(false);
        let mut s = Source::open(&root, &"a".repeat(64), &[input], a, 1024, &cancel).unwrap();
        let v = s.read(0, 1 << 20).unwrap();
        assert_eq!(v.camera.center, [12., 0., 0.]);
        assert_eq!(v.depth[0], 4.);
        assert!(v.depth[2].is_nan());
        let n = b.len();
        b[n - 1] ^= 1;
        fs::write(path, b).unwrap();
        assert!(s.read(0, 1 << 20).is_err());
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn block_bounds_signed_and_capped() {
        assert_eq!(
            blocks_for_bounds([0.; 3], 1., 2, [-0.1, 0., 0.], [0.1, 0., 0.], 2).unwrap(),
            vec![[-1, 0, 0], [0, 0, 0]]
        );
        assert!(blocks_for_bounds([0.; 3], 1., 2, [-0.1, 0., 0.], [0.1, 0., 0.], 1).is_err());
    }
}
