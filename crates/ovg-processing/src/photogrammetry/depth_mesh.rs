//! Camera-depth surface patches from actual geometric stereo depth.
//! A tile owns its upper-left cell corners and reads one extra vertex on
//! right/bottom. Adjacent tiles share edge vertices but never duplicate faces.
//! Single-view surfaces are not watertight and require multi-view fusion.
use super::{
    dense_io::DepthReader,
    mesh::{Mesh, Vertex},
    ortho::Camera,
    tiles::Window,
};
use std::io::{Read, Seek};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Depth(super::dense_io::Error),
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub min_z: f32,
    pub max_z: f32,
    pub max_depth_jump: f64,
    pub max_relative_jump: f64,
    pub max_edge: f64,
    pub min_area: f64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_work_bytes: u64,
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn norm(a: [f64; 3]) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn build<R: Read + Seek>(
    reader: &mut DepthReader<R>,
    camera: Camera,
    image_width: u32,
    image_height: u32,
    core: Window,
    origin: [f64; 3],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Mesh, Error> {
    let h = reader.header();
    // Caller must supply camera calibrated for this exact undistorted depth raster.
    if !camera.valid()
        || h.width != image_width
        || h.height != image_height
        || h.width < 2
        || h.height < 2
        || core.width == 0
        || core.height == 0
        || core.width > 1024
        || core.height > 1024
        || core.x.checked_add(core.width).is_none_or(|v| v >= h.width)
        || core
            .y
            .checked_add(core.height)
            .is_none_or(|v| v >= h.height)
        || !origin.iter().all(|v| v.is_finite())
        || !p.min_z.is_finite()
        || !p.max_z.is_finite()
        || p.min_z <= 0.
        || p.max_z <= p.min_z
        || ![
            p.max_depth_jump,
            p.max_relative_jump,
            p.max_edge,
            p.min_area,
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
        || p.max_vertices == 0
        || p.max_triangles == 0
    {
        return Err(Error::Invalid);
    }
    let w = core.width + 1;
    let height = core.height + 1;
    let n = u64::from(w) * u64::from(height);
    let max_t = u64::from(core.width) * u64::from(core.height) * 2;
    if n > p.max_vertices as u64
        || max_t > p.max_triangles as u64
        || n * 64 + max_t * 24 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    let z = reader
        .window(
            Window {
                x: core.x,
                y: core.y,
                width: w,
                height,
            },
            p.max_work_bytes,
        )
        .map_err(Error::Depth)?;
    let mut vertices = Vec::with_capacity(n as usize);
    let mut ids = vec![None; n as usize];
    for (i, &d) in z.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if !d.is_finite() || d < p.min_z || d > p.max_z {
            continue;
        }
        let x = core.x + (i % w as usize) as u32;
        let y = core.y + (i / w as usize) as u32;
        let dz = f64::from(d);
        let v = [
            (f64::from(x) - camera.cx) * dz / camera.fx,
            (f64::from(y) - camera.cy) * dz / camera.fy,
            dz,
        ];
        let xyz: [f64; 3] = std::array::from_fn(|k| {
            camera.center[k] - origin[k]
                + (0..3)
                    .map(|j| camera.world_to_camera[j][k] * v[j])
                    .sum::<f64>()
        });
        if xyz.iter().any(|v| !v.is_finite() || v.abs() > 1e7) {
            return Err(Error::Invalid);
        }
        ids[i] = Some(vertices.len() as u32);
        vertices.push(Vertex {
            xyz: xyz.map(|v| v as f32),
            uv: [
                (x as f32 + 0.5) / h.width as f32,
                (y as f32 + 0.5) / h.height as f32,
            ],
        });
    }
    let mut triangles = Vec::with_capacity(max_t as usize);
    let w = w as usize;
    for y in 0..core.height as usize {
        if stop() {
            return Err(Error::Cancelled);
        }
        for x in 0..core.width as usize {
            let a = y * w + x;
            let b = a + 1;
            let c = a + w;
            let d = c + 1;
            // Choose the diagonal with less depth discontinuity when both are valid.
            let diag = |i: usize, j: usize| {
                if ids[i].is_some() && ids[j].is_some() {
                    (z[i] - z[j]).abs()
                } else {
                    f32::INFINITY
                }
            };
            let candidates = if diag(a, d) < diag(b, c) {
                [[a, d, b], [a, c, d]]
            } else {
                [[a, c, b], [b, c, d]]
            };
            for t in candidates {
                let [Some(i), Some(j), Some(k)] = t.map(|v| ids[v]) else {
                    continue;
                };
                let depths = t.map(|v| f64::from(z[v]));
                let lo = depths.into_iter().fold(f64::INFINITY, f64::min);
                let hi = depths.into_iter().fold(f64::NEG_INFINITY, f64::max);
                if hi - lo > p.max_depth_jump.min(p.max_relative_jump * lo) {
                    continue;
                }
                let [a, b, c] = [i, j, k].map(|v| vertices[v as usize].xyz.map(f64::from));
                let ab = sub(b, a);
                let ac = sub(c, a);
                let bc = sub(c, b);
                if norm(ab) > p.max_edge
                    || norm(ac) > p.max_edge
                    || norm(bc) > p.max_edge
                    || norm(cross(ab, ac)) * 0.5 < p.min_area
                {
                    continue;
                }
                triangles.push([i, j, k]);
            }
        }
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(Mesh {
        origin,
        vertices,
        triangles,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn camera() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 10.,
            fy: 10.,
            cx: 0.,
            cy: 0.,
        }
    }
    fn policy() -> Policy {
        Policy {
            min_z: 1.,
            max_z: 100.,
            max_depth_jump: 2.,
            max_relative_jump: 0.2,
            max_edge: 5.,
            min_area: 0.001,
            max_vertices: 100,
            max_triangles: 100,
            max_work_bytes: 1 << 20,
        }
    }
    fn reader(z: &[f32]) -> DepthReader<Cursor<Vec<u8>>> {
        let mut b = b"3&2&1&".to_vec();
        for v in z {
            b.extend(v.to_le_bytes());
        }
        DepthReader::open(Cursor::new(b), 6).unwrap()
    }
    #[test]
    fn adjacent_patches_share_edge_without_duplicate_cells() {
        let mut d = reader(&[10.; 6]);
        let a = build(
            &mut d,
            camera(),
            3,
            2,
            Window {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            [0.; 3],
            policy(),
            || false,
        )
        .unwrap();
        let b = build(
            &mut d,
            camera(),
            3,
            2,
            Window {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            [0.; 3],
            policy(),
            || false,
        )
        .unwrap();
        assert_eq!(a.triangles.len() + b.triangles.len(), 4);
        assert_eq!(a.vertices[1], b.vertices[0]);
        assert_eq!(a.vertices[3], b.vertices[2]);
    }
    #[test]
    fn rejects_depth_jump_and_mismatched_camera_raster() {
        let mut d = reader(&[10., 40., 40., 10., 40., 40.]);
        let w = Window {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        assert!(
            build(&mut d, camera(), 3, 2, w, [0.; 3], policy(), || false)
                .unwrap()
                .triangles
                .is_empty()
        );
        assert!(build(&mut d, camera(), 4, 2, w, [0.; 3], policy(), || false).is_err());
    }
}
