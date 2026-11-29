//! Sparse active-block orchestration around the bounded CPU TSDF kernel.
//! Caller supplies verified active block IDs and immutable calibrated depths.
//! Adjacent blocks own disjoint cells with a shared node plane; vertices
//! remain independent GLB objects (no cross-block weld or crack certification).
use super::{depth::DepthMap, disk_store, glb_export, ortho::Camera, tsdf};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::Path};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Empty,
    Source,
    Volume(tsdf::Error),
    Export(glb_export::Error),
    Store(disk_store::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub volume: tsdf::Policy,
    pub block_cells: u32,
    pub max_blocks: usize,
    pub max_views: usize,
    pub max_source_bytes: u64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_glb_bytes: u64,
    pub max_output_bytes: u64,
    pub max_work_bytes: u64,
    pub max_total_samples: u64,
}
pub struct View {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub depth: Vec<f32>,
    pub confidence: Option<Vec<f32>>,
}
/// Trusted source must enforce the supplied byte limit BEFORE allocation,
/// bind each index to a unique immutable camera/depth identity, and return
/// the exact same calibration and raster on every call.
pub trait Source {
    fn count(&self) -> usize;
    fn read(&mut self, index: usize, max_bytes: u64) -> Result<View, Error>;
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub index: [i32; 3],
    pub origin: [f64; 3],
    pub vertices: u64,
    pub triangles: u64,
    pub sha256: String,
    pub bytes: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub input_sha256: String,
    pub epsg: u16,
    pub origin: [f64; 3],
    pub spacing: f64,
    pub block_cells: u32,
    pub requested_blocks: u64,
    pub empty_blocks: Vec<[i32; 3]>,
    pub blocks: Vec<Block>,
}
#[derive(Debug)]
pub struct Receipt {
    pub sha256: String,
    pub manifest: Manifest,
}
pub fn build(
    source: &mut impl Source,
    input_sha256: &str,
    indices: &[[i32; 3]],
    root: &Path,
    origin: [f64; 3],
    spacing: f64,
    epsg: u16,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    let views = source.count();
    if !super::digest(input_sha256)
        || !root.is_absolute()
        || root.exists()
        || !origin.iter().all(|v| v.is_finite())
        || !spacing.is_finite()
        || spacing <= 0.
        || epsg == 0
        || epsg >= 32767
        || !(2..=128).contains(&p.block_cells)
        || indices.is_empty()
        || p.max_blocks > 100000
        || indices.len() > p.max_blocks
        || views == 0
        || views > p.max_views
        || views > usize::from(p.volume.max_views)
        || views < usize::from(p.volume.min_views)
        || p.max_source_bytes == 0
        || p.max_glb_bytes == 0
        || p.max_glb_bytes > 256 << 20
        || p.max_vertices == 0
        || p.max_triangles == 0
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(p.block_cells + 1).pow(3);
    let work = p
        .volume
        .max_work_bytes
        .checked_add(p.max_source_bytes)
        .and_then(|v| v.checked_add(p.max_glb_bytes * 2))
        .and_then(|v| v.checked_add(indices.len() as u64 * 2048))
        .ok_or(Error::Limit)?;
    let samples = n
        .checked_mul(views as u64)
        .and_then(|v| v.checked_mul(indices.len() as u64))
        .ok_or(Error::Limit)?;
    if work > p.max_work_bytes || samples > p.max_total_samples || n > p.volume.max_nodes {
        return Err(Error::Limit);
    }
    let ids: BTreeSet<_> = indices.iter().copied().collect();
    if ids.len() != indices.len()
        || indices
            .iter()
            .flatten()
            .any(|v| v.unsigned_abs() > 1_000_000)
    {
        return Err(Error::Invalid);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    fs::create_dir(root)?;
    let result = (|| {
        let store = disk_store::Store::open(root).map_err(Error::Store)?;
        let mut manifest = Manifest {
            version: 1,
            input_sha256: input_sha256.into(),
            epsg,
            origin,
            spacing,
            block_cells: p.block_cells,
            requested_blocks: ids.len() as u64,
            empty_blocks: vec![],
            blocks: vec![],
        };
        let mut bytes = 0u64;
        for index in ids {
            if stop() {
                return Err(Error::Cancelled);
            }
            let local_origin: [f64; 3] = std::array::from_fn(|k| {
                origin[k] + f64::from(index[k]) * f64::from(p.block_cells) * spacing
            });
            if !local_origin.iter().all(|v| v.is_finite()) {
                return Err(Error::Invalid);
            }
            let mut volume = tsdf::Volume::new(
                tsdf::Grid {
                    origin: local_origin,
                    spacing,
                    nodes: [p.block_cells + 1; 3],
                },
                p.volume,
            )
            .map_err(Error::Volume)?;
            for i in 0..views {
                if stop() {
                    return Err(Error::Cancelled);
                }
                let v = source.read(i, p.max_source_bytes)?;
                let pixels = u64::from(v.width) * u64::from(v.height);
                if pixels == 0
                    || pixels > 100_000_000
                    || v.depth.len() as u64 != pixels
                    || v.confidence
                        .as_ref()
                        .is_some_and(|q| q.len() as u64 != pixels)
                    || pixels * (if v.confidence.is_some() { 8 } else { 4 }) > p.max_source_bytes
                {
                    return Err(Error::Limit);
                }
                volume
                    .integrate(
                        DepthMap {
                            width: v.width,
                            height: v.height,
                            z: &v.depth,
                            confidence: v.confidence.as_deref(),
                            rgb: None,
                        },
                        v.camera,
                        &mut stop,
                    )
                    .map_err(Error::Volume)?;
            }
            let mesh = match volume.mesh(p.max_vertices, p.max_triangles, &mut stop) {
                Ok(m) => m,
                Err(tsdf::Error::Empty) => {
                    manifest.empty_blocks.push(index);
                    continue;
                }
                Err(e) => return Err(Error::Volume(e)),
            };
            drop(volume);
            let data = glb_export::encode(&mesh, epsg, p.max_glb_bytes).map_err(Error::Export)?;
            bytes = bytes.checked_add(data.len() as u64).ok_or(Error::Limit)?;
            if bytes > p.max_output_bytes {
                return Err(Error::Limit);
            }
            let (sha256, bytes) = store.put(&data).map_err(Error::Store)?;
            manifest.blocks.push(Block {
                index,
                origin: local_origin,
                vertices: mesh.vertices.len() as u64,
                triangles: mesh.triangles.len() as u64,
                sha256,
                bytes,
            });
        }
        if manifest.blocks.is_empty() {
            return Err(Error::Empty);
        }
        let data = serde_json::to_vec(&manifest).map_err(|_| Error::Invalid)?;
        if data.len() > 32 * 1024 * 1024
            || bytes
                .checked_add(data.len() as u64)
                .is_none_or(|v| v > p.max_output_bytes)
        {
            return Err(Error::Limit);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        if !disk_store::publish_new(root, "tsdf-blocks.json", &data).map_err(Error::Store)? {
            return Err(Error::Invalid);
        }
        Ok(Receipt {
            sha256: disk_store::hash(&data),
            manifest,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(root);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Plane;
    impl Source for Plane {
        fn count(&self) -> usize {
            2
        }
        fn read(&mut self, _: usize, max_bytes: u64) -> Result<View, Error> {
            if max_bytes < 100 {
                return Err(Error::Limit);
            }
            Ok(View {
                camera: Camera {
                    world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    center: [0.; 3],
                    fx: 1.,
                    fy: 1.,
                    cx: 2.,
                    cy: 2.,
                },
                width: 5,
                height: 5,
                depth: vec![5.2; 25],
                confidence: None,
            })
        }
    }
    #[test]
    fn two_adjacent_blocks_publish_verified_glbs() {
        let root = std::env::temp_dir().join(format!("ovg-tsdf-{}", uuid::Uuid::new_v4()));
        let p = Policy {
            volume: tsdf::Policy {
                truncation: 2.,
                min_depth: 1.,
                max_depth: 10.,
                min_confidence: 0.5,
                min_views: 2,
                max_views: 2,
                max_nodes: 27,
                max_samples: 54,
                max_work_bytes: 1 << 20,
            },
            block_cells: 2,
            max_blocks: 2,
            max_views: 2,
            max_source_bytes: 1024,
            max_vertices: 200,
            max_triangles: 200,
            max_glb_bytes: 65536,
            max_output_bytes: 1 << 20,
            max_work_bytes: 4 << 20,
            max_total_samples: 108,
        };
        let q = build(
            &mut Plane,
            &"a".repeat(64),
            &[[0, 0, 0], [1, 0, 0]],
            &root,
            [-1., -1., 4.],
            1.,
            32648,
            p,
            || false,
        )
        .unwrap();
        assert_eq!(q.manifest.blocks.len(), 2);
        assert_eq!(q.manifest.blocks[1].origin, [1., -1., 4.]);
        let store = disk_store::Store::open(&root).unwrap();
        for b in q.manifest.blocks {
            store.verify(&b.sha256, b.bytes).unwrap();
        }
        let _ = fs::remove_dir_all(root);
    }
}
