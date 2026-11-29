//! Bounded per-face texture charts from visibility-qualified multiview samples.
//! Fixed texel side per triangle, duplicated chart vertices and edge extension.
//! No global UV parameterization or optimal texel-density packing.
use super::{
    mesh::{Mesh, Vertex},
    texture_atlas::{self, Atlas, Rect},
    texture_visibility as vis,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Uncovered { face: usize, x: u32, y: u32 },
    Visibility(vis::Error),
    Export(texture_atlas::Error),
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub side: u32,
    pub padding: u32,
    pub atlas_width: u32,
    pub atlas_max_height: u32,
    pub max_faces: usize,
    pub max_pixels: u64,
    pub max_view_samples: u64,
    pub max_work_bytes: u64,
}
pub struct Baked {
    pub atlas: Atlas,
    pub surface_texels: u64,
    pub blended_texels: u64,
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}
fn normal(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<[f64; 3]> {
    let u = sub(b, a);
    let v = sub(c, a);
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = n[0].hypot(n[1]).hypot(n[2]);
    (len.is_finite() && len > 0.).then(|| n.map(|v| v / len))
}
/// Each square chart contains a right-triangle UV domain. Its unused half
/// and gutter extend the nearest valid triangle texel, not inferred geometry.
/// Boundary samples use the same world positions on neighboring faces, but
/// face-normal-dependent weights may differ; seams are not guaranteed absent.
pub fn bake(
    mesh: &Mesh,
    sampler: &vis::Sampler<'_>,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Baked, Error> {
    let n = mesh.triangles.len();
    if n == 0
        || mesh.vertices.is_empty()
        || !mesh.origin.iter().all(|v| v.is_finite())
        || !(2..=256).contains(&p.side)
        || !(1..=16).contains(&p.padding)
        || p.atlas_width == 0
        || p.atlas_width > 8192
        || p.atlas_max_height == 0
        || p.atlas_max_height > 8192
    {
        return Err(Error::Invalid);
    }
    if n > p.max_faces.min(1_000_000) || mesh.vertices.len() > 4_000_000 {
        return Err(Error::Limit);
    }
    let pitch = p.side + 2 * p.padding;
    let cols = p.atlas_width / pitch;
    if cols == 0 {
        return Err(Error::Limit);
    }
    let rows = (n as u64).div_ceil(u64::from(cols));
    let height = rows * u64::from(pitch);
    let pixels = height * u64::from(p.atlas_width);
    let per_face = u64::from(p.side) * (u64::from(p.side) + 1) / 2;
    let samples = (n as u64)
        .checked_mul(per_face)
        .and_then(|v| v.checked_mul(sampler.view_count() as u64))
        .ok_or(Error::Limit)?;
    let work = pixels * 3 + n as u64 * 128 + u64::from(p.side).pow(2) * 3 + 65536;
    if height > u64::from(p.atlas_max_height)
        || pixels > p.max_pixels.min(32_000_000)
        || samples > p.max_view_samples
        || work > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let height = height as u32;
    let mut atlas = Atlas {
        mesh: Mesh {
            origin: mesh.origin,
            vertices: Vec::with_capacity(n * 3),
            triangles: Vec::with_capacity(n),
        },
        width: p.atlas_width,
        height,
        rgb: vec![0; pixels as usize * 3],
        rects: Vec::with_capacity(n),
    };
    let mut surface_texels = 0u64;
    let mut blended_texels = 0u64;
    let mut chart = vec![0u8; p.side as usize * p.side as usize * 3];
    let last = p.side - 1;
    for (i, t) in mesh.triangles.iter().enumerate() {
        if stop() {
            return Err(Error::Cancelled);
        }
        if t.iter().any(|&v| v as usize >= mesh.vertices.len())
            || t[0] == t[1]
            || t[1] == t[2]
            || t[2] == t[0]
        {
            return Err(Error::Invalid);
        }
        let xyz = t.map(|v| mesh.vertices[v as usize].xyz);
        if xyz.iter().flatten().any(|v| !v.is_finite()) {
            return Err(Error::Invalid);
        }
        let [a, b, c] = xyz.map(|v| v.map(f64::from));
        let normal = normal(a, b, c).ok_or(Error::Invalid)?;
        for y in 0..p.side {
            if stop() {
                return Err(Error::Cancelled);
            }
            for x in 0..p.side - y {
                let u = f64::from(x) / f64::from(last);
                let v = f64::from(y) / f64::from(last);
                let point = std::array::from_fn(|k| a[k] * (1. - u - v) + b[k] * u + c[k] * v);
                let q = sampler
                    .sample(mesh.origin, point, normal)
                    .map_err(Error::Visibility)?
                    .ok_or(Error::Uncovered { face: i, x, y })?;
                let at = (y as usize * p.side as usize + x as usize) * 3;
                chart[at..at + 3].copy_from_slice(&q.rgb);
                surface_texels += 1;
                if q.views > 1 {
                    blended_texels += 1;
                }
            }
        }
        let x = (i as u32 % cols) * pitch + p.padding;
        let y = (i as u32 / cols) * pitch + p.padding;
        for yy in 0..pitch {
            if stop() {
                return Err(Error::Cancelled);
            }
            for xx in 0..pitch {
                let mut sx = xx.saturating_sub(p.padding).min(last);
                let mut sy = yy.saturating_sub(p.padding).min(last);
                if sx + sy > last {
                    let excess = sx + sy - last;
                    sx -= excess / 2;
                    sy -= excess - excess / 2;
                }
                let src = (sy as usize * p.side as usize + sx as usize) * 3;
                let dst = ((y - p.padding + yy) as usize * atlas.width as usize
                    + (x - p.padding + xx) as usize)
                    * 3;
                atlas.rgb[dst..dst + 3].copy_from_slice(&chart[src..src + 3]);
            }
        }
        let corners = [[0, 0], [last, 0], [0, last]];
        let base = atlas.mesh.vertices.len() as u32;
        for k in 0..3 {
            let uv = [
                (x as f32 + corners[k][0] as f32 + 0.5) / atlas.width as f32,
                (y as f32 + corners[k][1] as f32 + 0.5) / height as f32,
            ];
            atlas.mesh.vertices.push(Vertex { xyz: xyz[k], uv });
        }
        atlas.mesh.triangles.push([base, base + 1, base + 2]);
        atlas.rects.push(Rect {
            x,
            y,
            width: p.side,
            height: p.side,
        });
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(Baked {
        atlas,
        surface_texels,
        blended_texels,
    })
}
pub fn encode(
    b: &Baked,
    epsg: u16,
    max_bytes: u64,
    max_work_bytes: u64,
    stop: impl FnMut() -> bool,
) -> Result<Vec<u8>, Error> {
    texture_atlas::encode_glb(&b.atlas, epsg, max_bytes, max_work_bytes, stop)
        .map_err(Error::Export)
}
#[cfg(test)]
mod tests {
    use super::super::ortho::Camera;
    use super::*;
    fn mesh() -> Mesh {
        Mesh {
            origin: [0.; 3],
            vertices: vec![
                Vertex {
                    xyz: [0., 0., 5.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [0., 0.2, 5.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [0.2, 0., 5.],
                    uv: [0.; 2],
                },
            ],
            triangles: vec![[0, 1, 2]],
        }
    }
    fn p() -> Policy {
        Policy {
            side: 3,
            padding: 1,
            atlas_width: 5,
            atlas_max_height: 5,
            max_faces: 1,
            max_pixels: 25,
            max_view_samples: 6,
            max_work_bytes: 1 << 20,
        }
    }
    fn vp() -> vis::Policy {
        vis::Policy {
            min_cos: 0.1,
            absolute_z_tolerance: 0.01,
            relative_z_tolerance: 0.,
            max_color_delta: 1.,
            min_views: 1,
            max_views: 1,
            max_source_bytes: 1024,
        }
    }
    fn view<'a>(d: &'a [f32]) -> vis::View<'a> {
        vis::View {
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                center: [0.; 3],
                fx: 10.,
                fy: 10.,
                cx: 1.,
                cy: 1.,
            },
            width: 4,
            height: 4,
            rgb: &[100; 48],
            depth: d,
            gain: [1.; 3],
        }
    }
    #[test]
    fn bakes_and_extends_valid_chart() {
        let v = [view(&[5.; 16])];
        let s = vis::Sampler::new(&v, vp()).unwrap();
        let q = bake(&mesh(), &s, p(), || false).unwrap();
        assert_eq!(q.surface_texels, 6);
        assert_eq!(q.atlas.rgb, vec![100; 75]);
        assert_eq!(q.atlas.mesh.vertices[0].uv, [0.3, 0.3]);
        let b = encode(&q, 32648, 16384, 1 << 20, || false).unwrap();
        assert_eq!(&b[..4], b"glTF");
    }
    #[test]
    fn occluded_surface_cannot_publish() {
        let v = [view(&[2.; 16])];
        let s = vis::Sampler::new(&v, vp()).unwrap();
        assert!(matches!(
            bake(&mesh(), &s, p(), || false),
            Err(Error::Uncovered { .. })
        ));
        assert!(matches!(
            bake(
                &mesh(),
                &s,
                Policy {
                    max_view_samples: 5,
                    ..p()
                },
                || false
            ),
            Err(Error::Limit)
        ));
    }
}
