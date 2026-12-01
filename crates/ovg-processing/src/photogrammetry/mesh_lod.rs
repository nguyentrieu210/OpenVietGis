//! Independent tile LOD ladders built from the original mesh. Immutable
//! GLBs, progressively coarser candidates and measured vertex displacement.
//! This is not a spatial parent/child tileset or a certified surface error.
use super::{disk_store, glb_export, mesh::Mesh, mesh_simplify as simplify};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Simplify(simplify::Error),
    Export(glb_export::Error),
    Store(disk_store::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub level: u32,
    pub vertices: u64,
    pub triangles: u64,
    pub max_displacement: f64,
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
    pub levels: Vec<Level>,
}
#[derive(Debug)]
pub struct Receipt {
    pub sha256: String,
    pub manifest: Manifest,
}
/// Shared bounded LOD traversal, reusable by native textured exporters.
/// Every coarser candidate comes from the original mesh, not accumulated error.
/// Unsafe or non-reducing candidates are skipped, never mislabeled as LODs.
pub(super) fn visit_levels<E: From<Error>>(
    mesh: &Mesh,
    policies: &[simplify::Policy],
    mut stop: impl FnMut() -> bool,
    mut visit: impl FnMut(&Mesh, f64) -> Result<(), E>,
) -> Result<(), E> {
    if policies.is_empty()
        || policies.len() > 12
        || policies.windows(2).any(|w| {
            w[0].cell_size >= w[1].cell_size || w[0].max_displacement > w[1].max_displacement
        })
    {
        return Err(Error::Invalid.into());
    }
    if stop() {
        return Err(Error::Cancelled.into());
    }
    visit(mesh, 0.)?;
    let (mut triangles, mut displacement) = (mesh.triangles.len(), 0.);
    for &policy in policies {
        if stop() {
            return Err(Error::Cancelled.into());
        }
        let reduced = match simplify::reduce_qem(mesh, policy, &mut stop) {
            Ok(q) => q,
            Err(simplify::Error::Unsafe | simplify::Error::Empty) => continue,
            Err(e) => return Err(Error::Simplify(e).into()),
        };
        if reduced.mesh.triangles.len() >= triangles
            || reduced.max_vertex_displacement < displacement
        {
            continue;
        }
        visit(&reduced.mesh, reduced.max_vertex_displacement)?;
        triangles = reduced.mesh.triangles.len();
        displacement = reduced.max_vertex_displacement;
    }
    if stop() {
        return Err(Error::Cancelled.into());
    }
    Ok(())
}

pub fn build(
    mesh: &Mesh,
    input_sha256: &str,
    epsg: u16,
    root: &Path,
    policies: &[simplify::Policy],
    max_glb: u64,
    max_total: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    if !root.is_absolute()
        || root.exists()
        || !super::digest(input_sha256)
        || policies.is_empty()
        || policies.len() > 12
        || max_glb == 0
        || max_glb > 256 << 20
        || max_total < max_glb
    {
        return Err(Error::Invalid);
    }
    if policies
        .windows(2)
        .any(|w| w[0].cell_size >= w[1].cell_size || w[0].max_displacement > w[1].max_displacement)
    {
        return Err(Error::Invalid);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    fs::create_dir(root)?;
    let result = (|| {
        let store = disk_store::Store::open(root).map_err(Error::Store)?;
        let mut m = Manifest {
            version: 1,
            input_sha256: input_sha256.into(),
            epsg,
            origin: mesh.origin,
            levels: vec![],
        };
        let mut total = 0u64;
        let mut write = |mesh: &Mesh, d: f64, m: &mut Manifest| -> Result<(), Error> {
            let data = glb_export::encode(mesh, epsg, max_glb).map_err(Error::Export)?;
            total = total.checked_add(data.len() as u64).ok_or(Error::Limit)?;
            if total > max_total {
                return Err(Error::Limit);
            }
            let (sha256, bytes) = store.put(&data).map_err(Error::Store)?;
            m.levels.push(Level {
                level: m.levels.len() as u32,
                vertices: mesh.vertices.len() as u64,
                triangles: mesh.triangles.len() as u64,
                max_displacement: d,
                sha256,
                bytes,
            });
            Ok(())
        };
        visit_levels(mesh, policies, &mut stop, |msh, delta| {
            write(msh, delta, &mut m)
        })?;
        let b = serde_json::to_vec(&m).map_err(|_| Error::Invalid)?;
        if total
            .checked_add(b.len() as u64)
            .is_none_or(|n| n > max_total)
        {
            return Err(Error::Limit);
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        if !disk_store::publish_new(root, "mesh-lod.json", &b).map_err(Error::Store)? {
            return Err(Error::Invalid);
        }
        Ok(Receipt {
            sha256: disk_store::hash(&b),
            manifest: m,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(root);
    }
    result
}
/// Coarsest level under projected vertex-displacement heuristic and triangle
/// budget. Distance must be conservative distance to the tile bounds.
pub fn select(
    m: &Manifest,
    distance: f64,
    focal_px: f64,
    target_px: f64,
    max_triangles: u64,
) -> Result<&Level, Error> {
    if m.version != 1
        || !super::digest(&m.input_sha256)
        || m.epsg == 0
        || m.levels.is_empty()
        || m.levels.len() > 13
        || ![distance, focal_px, target_px]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
        || max_triangles == 0
    {
        return Err(Error::Invalid);
    }
    for (i, l) in m.levels.iter().enumerate() {
        if l.level != i as u32
            || l.vertices == 0
            || l.triangles == 0
            || l.bytes == 0
            || !super::digest(&l.sha256)
            || !l.max_displacement.is_finite()
            || l.max_displacement < 0.
            || i == 0 && l.max_displacement != 0.
            || i > 0
                && (l.triangles >= m.levels[i - 1].triangles
                    || l.max_displacement < m.levels[i - 1].max_displacement)
        {
            return Err(Error::Invalid);
        }
    }
    m.levels
        .iter()
        .rev()
        .find(|l| {
            l.triangles <= max_triangles && l.max_displacement * focal_px / distance <= target_px
        })
        .ok_or(Error::Limit)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_by_error_and_budget() {
        let m = Manifest {
            version: 1,
            input_sha256: "a".repeat(64),
            epsg: 32648,
            origin: [0.; 3],
            levels: vec![
                Level {
                    level: 0,
                    vertices: 100,
                    triangles: 100,
                    max_displacement: 0.,
                    sha256: "b".repeat(64),
                    bytes: 100,
                },
                Level {
                    level: 1,
                    vertices: 20,
                    triangles: 20,
                    max_displacement: 0.5,
                    sha256: "c".repeat(64),
                    bytes: 20,
                },
            ],
        };
        assert_eq!(select(&m, 100., 100., 1., 100).unwrap().level, 1);
        assert_eq!(select(&m, 10., 100., 1., 100).unwrap().level, 0);
        assert!(select(&m, 10., 100., 1., 20).is_err());
    }
}
