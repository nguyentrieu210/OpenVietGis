//! Bounded CPU projective TSDF fusion of calibrated camera-Z depth images.
//! One regular volume block with shared grid-node coordinates. Extract only
//! fully observed tetrahedra; no fill of unknown space or watertightness claim.
use super::{
    depth::DepthMap,
    mesh::{Mesh, Vertex},
    ortho::Camera,
};
use std::collections::BTreeMap;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Empty,
}
#[derive(Debug, Clone, Copy)]
pub struct Grid {
    pub origin: [f64; 3],
    pub spacing: f64,
    pub nodes: [u32; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub truncation: f64,
    pub min_depth: f32,
    pub max_depth: f32,
    pub min_confidence: f32,
    pub min_views: u16,
    pub max_views: u16,
    pub max_nodes: u64,
    pub max_samples: u64,
    pub max_work_bytes: u64,
}
#[derive(Clone, Copy, Default)]
struct Sample {
    sum: f64,
    weight: f64,
    views: u16,
}
pub struct Volume {
    grid: Grid,
    policy: Policy,
    samples: Vec<Sample>,
    views: u16,
    failed: bool,
}
impl Volume {
    pub fn new(grid: Grid, p: Policy) -> Result<Self, Error> {
        if grid.nodes.iter().any(|&v| !(2..=2048).contains(&v))
            || !grid.origin.iter().all(|v| v.is_finite())
            || !grid.spacing.is_finite()
            || grid.spacing <= 0.
            || !p.truncation.is_finite()
            || p.truncation < grid.spacing
            || !p.min_depth.is_finite()
            || !p.max_depth.is_finite()
            || p.min_depth <= 0.
            || p.max_depth <= p.min_depth
            || !p.min_confidence.is_finite()
            || !(0.0..=1.0).contains(&p.min_confidence)
            || p.min_views == 0
            || p.max_views < p.min_views
            || p.max_views > 4096
        {
            return Err(Error::Invalid);
        }
        let n = grid.nodes.iter().map(|&v| u64::from(v)).product::<u64>();
        if n > p.max_nodes
            || n > 16_000_000
            || n * 32 > p.max_work_bytes
            || n * u64::from(p.max_views) > p.max_samples
        {
            return Err(Error::Limit);
        }
        if (0..3).any(|i| {
            !((f64::from(grid.nodes[i] - 1) * grid.spacing) + grid.origin[i]).is_finite()
                || f64::from(grid.nodes[i] - 1) * grid.spacing > 1e7
        }) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            grid,
            policy: p,
            samples: vec![Sample::default(); n as usize],
            views: 0,
            failed: false,
        })
    }
    fn local(&self, i: usize) -> [f64; 3] {
        let w = self.grid.nodes[0] as usize;
        let h = self.grid.nodes[1] as usize;
        [
            (i % w) as f64 * self.grid.spacing,
            ((i / w) % h) as f64 * self.grid.spacing,
            (i / (w * h)) as f64 * self.grid.spacing,
        ]
    }
    /// Integrates one independently identified view (caller prevents duplicate
    /// views). Nearest valid pixel; avoids interpolation across missing depth.
    /// A cancelled integration poisons the volume so partial observations cannot
    /// accidentally be published as a finished mesh.
    pub fn integrate(
        &mut self,
        map: DepthMap<'_>,
        c: Camera,
        mut stop: impl FnMut() -> bool,
    ) -> Result<(), Error> {
        let p = self.policy;
        let n = u64::from(map.width) * u64::from(map.height);
        if self.failed
            || !c.valid()
            || map.width == 0
            || map.height == 0
            || n > 100_000_000
            || map.z.len() as u64 != n
            || map.confidence.is_some_and(|v| v.len() as u64 != n)
        {
            return Err(Error::Invalid);
        }
        if self.views >= p.max_views {
            return Err(Error::Limit);
        }
        self.failed = true;
        let offset: [f64; 3] = std::array::from_fn(|k| self.grid.origin[k] - c.center[k]);
        if !offset.iter().all(|v| v.is_finite()) {
            return Err(Error::Invalid);
        }
        for i in 0..self.samples.len() {
            if i % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let local = self.local(i);
            let d: [f64; 3] = std::array::from_fn(|k| offset[k] + local[k]);
            let q: [f64; 3] =
                std::array::from_fn(|k| (0..3).map(|j| c.world_to_camera[k][j] * d[j]).sum());
            if !q.iter().all(|v| v.is_finite()) {
                return Err(Error::Invalid);
            }
            if q[2] <= 0. {
                continue;
            }
            let u = (c.fx * q[0] / q[2] + c.cx).round();
            let v = (c.fy * q[1] / q[2] + c.cy).round();
            if !u.is_finite()
                || !v.is_finite()
                || u < 0.
                || v < 0.
                || u >= f64::from(map.width)
                || v >= f64::from(map.height)
            {
                continue;
            }
            let j = v as usize * map.width as usize + u as usize;
            let z = map.z[j];
            let weight = map.confidence.map_or(1., |a| a[j]);
            if !z.is_finite()
                || z < p.min_depth
                || z > p.max_depth
                || !weight.is_finite()
                || weight <= 0.
                || weight < p.min_confidence
                || weight > 1.
            {
                continue;
            }
            let sdf = f64::from(z) - q[2];
            // Narrow-band only: do not mark distant or occluded space as measured.
            if sdf.abs() > p.truncation {
                continue;
            }
            let a = &mut self.samples[i];
            let w = f64::from(weight);
            a.sum += w * (sdf / p.truncation);
            a.weight += w;
            a.views += 1;
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        self.views += 1;
        self.failed = false;
        Ok(())
    }
    pub fn value(&self, i: usize) -> Option<f64> {
        if self.failed {
            return None;
        }
        let a = self.samples.get(i)?;
        (a.views >= self.policy.min_views && a.weight > 0.).then(|| a.sum / a.weight)
    }
    /// Globally consistent tetrahedral decomposition along each cube's 0–7
    /// diagonal; shared edge IDs within this block. Zero-valued grid nodes use
    /// a single key so exactly-on-surface intersections do not create cracks.
    /// UVs are placeholders; output requires a separate texture bake.
    pub fn mesh(
        &self,
        max_vertices: usize,
        max_triangles: usize,
        mut stop: impl FnMut() -> bool,
    ) -> Result<Mesh, Error> {
        if self.failed
            || self.views < self.policy.min_views
            || max_vertices == 0
            || max_triangles == 0
            || max_vertices > 4_000_000
            || max_triangles > 8_000_000
        {
            return Err(Error::Invalid);
        }
        let work =
            self.samples.len() as u64 * 32 + max_vertices as u64 * 160 + max_triangles as u64 * 24;
        if work > self.policy.max_work_bytes {
            return Err(Error::Limit);
        }
        let mut mesh = Mesh {
            origin: self.grid.origin,
            vertices: vec![],
            triangles: vec![],
        };
        let mut edges = BTreeMap::<(usize, usize), u32>::new();
        let [w, h, d] = self.grid.nodes.map(|v| v as usize);
        const T: [[usize; 4]; 6] = [
            [0, 1, 3, 7],
            [0, 3, 2, 7],
            [0, 2, 6, 7],
            [0, 6, 4, 7],
            [0, 4, 5, 7],
            [0, 5, 1, 7],
        ];
        for z in 0..d - 1 {
            for y in 0..h - 1 {
                if stop() {
                    return Err(Error::Cancelled);
                }
                for x in 0..w - 1 {
                    let a = (z * h + y) * w + x;
                    let k = w * h;
                    let cube = [
                        a,
                        a + 1,
                        a + w,
                        a + w + 1,
                        a + k,
                        a + k + 1,
                        a + k + w,
                        a + k + w + 1,
                    ];
                    for t in T {
                        let ids = t.map(|i| cube[i]);
                        let [Some(v0), Some(v1), Some(v2), Some(v3)] = ids.map(|i| self.value(i))
                        else {
                            continue;
                        };
                        let values = [v0, v1, v2, v3];
                        let neg: Vec<_> = (0..4).filter(|&i| values[i] < 0.).collect();
                        let pos: Vec<_> = (0..4).filter(|&i| values[i] >= 0.).collect();
                        if neg.is_empty() || pos.is_empty() {
                            continue;
                        }
                        let mut edge = |i: usize, j: usize| -> Result<u32, Error> {
                            let (a, b) = (ids[i], ids[j]);
                            let (va, vb) = (values[i], values[j]);
                            let key = if va == 0. {
                                (a, a)
                            } else if vb == 0. {
                                (b, b)
                            } else {
                                (a.min(b), a.max(b))
                            };
                            if let Some(&id) = edges.get(&key) {
                                return Ok(id);
                            }
                            if mesh.vertices.len() >= max_vertices {
                                return Err(Error::Limit);
                            }
                            let s = va / (va - vb);
                            let x = self.local(a);
                            let y = self.local(b);
                            let xyz: [f32; 3] =
                                std::array::from_fn(|k| (x[k] + (y[k] - x[k]) * s) as f32);
                            if !xyz.iter().all(|v| v.is_finite()) {
                                return Err(Error::Invalid);
                            }
                            let id = mesh.vertices.len() as u32;
                            mesh.vertices.push(Vertex { xyz, uv: [0.; 2] });
                            edges.insert(key, id);
                            Ok(id)
                        };
                        let triangles = match neg.len() {
                            1 => vec![[
                                edge(neg[0], pos[0])?,
                                edge(neg[0], pos[1])?,
                                edge(neg[0], pos[2])?,
                            ]],
                            3 => vec![[
                                edge(neg[0], pos[0])?,
                                edge(neg[1], pos[0])?,
                                edge(neg[2], pos[0])?,
                            ]],
                            2 => {
                                let (a, b, c, d) = (
                                    edge(neg[0], pos[0])?,
                                    edge(neg[0], pos[1])?,
                                    edge(neg[1], pos[0])?,
                                    edge(neg[1], pos[1])?,
                                );
                                vec![[a, b, d], [a, d, c]]
                            }
                            _ => unreachable!(),
                        };
                        let outside = self.local(ids[pos[0]]);
                        let inside = self.local(ids[neg[0]]);
                        for mut t in triangles {
                            if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                                continue;
                            }
                            let [a, b, c] = t.map(|i| mesh.vertices[i as usize].xyz.map(f64::from));
                            let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
                            let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
                            let n = [
                                u[1] * v[2] - u[2] * v[1],
                                u[2] * v[0] - u[0] * v[2],
                                u[0] * v[1] - u[1] * v[0],
                            ];
                            if n[0].hypot(n[1]).hypot(n[2])
                                <= self.grid.spacing * self.grid.spacing * 1e-12
                            {
                                continue;
                            }
                            if (0..3).map(|i| n[i] * (outside[i] - inside[i])).sum::<f64>() < 0. {
                                t.swap(1, 2);
                            }
                            if mesh.triangles.len() >= max_triangles {
                                return Err(Error::Limit);
                            }
                            mesh.triangles.push(t);
                        }
                    }
                }
            }
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        if mesh.triangles.is_empty() {
            return Err(Error::Empty);
        }
        Ok(mesh)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn grid() -> Grid {
        Grid {
            origin: [-1., -1., 4.],
            spacing: 1.,
            nodes: [3, 3, 3],
        }
    }
    fn p() -> Policy {
        Policy {
            truncation: 2.,
            min_depth: 1.,
            max_depth: 10.,
            min_confidence: 0.5,
            min_views: 2,
            max_views: 2,
            max_nodes: 27,
            max_samples: 54,
            max_work_bytes: 1 << 20,
        }
    }
    fn cam() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 1.,
            fy: 1.,
            cx: 2.,
            cy: 2.,
        }
    }
    fn map(z: &[f32]) -> DepthMap<'_> {
        DepthMap {
            width: 5,
            height: 5,
            z,
            confidence: None,
            rgb: None,
        }
    }
    #[test]
    fn two_views_extract_plane() {
        let mut v = Volume::new(grid(), p()).unwrap();
        let z = [5.2; 25];
        v.integrate(map(&z), cam(), || false).unwrap();
        assert!(v.value(0).is_none());
        v.integrate(map(&z), cam(), || false).unwrap();
        let m = v.mesh(200, 200, || false).unwrap();
        assert!(!m.triangles.is_empty());
        assert!(m.vertices.iter().all(|v| (v.xyz[2] - 1.2).abs() < 1e-5));
    }
    #[test]
    fn cancelled_volume_cannot_publish() {
        let mut v = Volume::new(grid(), p()).unwrap();
        assert_eq!(
            v.integrate(map(&[5.; 25]), cam(), || true),
            Err(Error::Cancelled)
        );
        assert!(v.mesh(200, 200, || false).is_err());
        assert!(v.integrate(map(&[5.; 25]), cam(), || false).is_err());
    }
}
