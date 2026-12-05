//! Orthophoto-mapped texture atlas baked from aligned, undistorted images.
//! Per face the best views by viewing angle and image resolution are kept;
//! a depth buffer rendered from the mesh rejects occluded samples; up to K
//! views are blended; push-pull inpainting fills texels that no view sees.
//! shortcut: planar UVs stretch texels on steep walls; upgrade to adaptive
//! charts when facade texturing is required.
use super::{
    mesh::Mesh,
    ortho::Camera,
    vector::{cross, dot, norm, sub},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Source,
}
/// Planar mapping of mesh-local XY to the atlas; north is the top row.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub min_x: f64,
    pub max_y: f64,
    pub texel_m: f64,
    pub width: u32,
    pub height: u32,
}
impl Mapping {
    /// Long side of the mesh's XY bounds spans `side` pixels, two-texel margin.
    pub fn new(mesh: &Mesh, side: u32) -> Result<Self, Error> {
        if !(16..=8192).contains(&side) || mesh.vertices.is_empty() {
            return Err(Error::Invalid);
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for v in &mesh.vertices {
            for i in 0..2 {
                lo[i] = lo[i].min(f64::from(v.xyz[i]));
                hi[i] = hi[i].max(f64::from(v.xyz[i]));
            }
        }
        let ext = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        if !ext.is_finite() || ext <= 0. {
            return Err(Error::Invalid);
        }
        let texel_m = ext / f64::from(side - 4);
        let dim = |e: f64| ((e / texel_m).ceil() as u32).saturating_add(4).min(side);
        Ok(Self {
            min_x: lo[0] - 2. * texel_m,
            max_y: hi[1] + 2. * texel_m,
            texel_m,
            width: dim(hi[0] - lo[0]),
            height: dim(hi[1] - lo[1]),
        })
    }
    pub fn valid(&self) -> bool {
        [self.min_x, self.max_y, self.texel_m]
            .iter()
            .all(|v| v.is_finite())
            && self.texel_m > 0.
            && (2..=8192).contains(&self.width)
            && (2..=8192).contains(&self.height)
    }
    /// Continuous atlas pixel coordinates with pixel centres at integers.
    fn pixel(&self, x: f64, y: f64) -> [f64; 2] {
        [
            (x - self.min_x) / self.texel_m - 0.5,
            (self.max_y - y) / self.texel_m - 0.5,
        ]
    }
    pub fn uv(&self, x: f32, y: f32) -> [f32; 2] {
        [
            ((f64::from(x) - self.min_x) / (self.texel_m * f64::from(self.width))) as f32,
            ((self.max_y - f64::from(y)) / (self.texel_m * f64::from(self.height))) as f32,
        ]
    }
    pub fn apply(&self, mesh: &mut Mesh) -> Result<(), Error> {
        for v in &mut mesh.vertices {
            v.uv = self.uv(v.xyz[0], v.xyz[1]);
            if !v.uv.iter().all(|x| (0. ..=1.).contains(x)) {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub views_per_face: usize,
    pub min_cos: f64,
    pub depth_side: u32,
    pub max_work_bytes: u64,
}
pub struct Baked {
    pub rgb: Vec<u8>,
    pub texels_inside: u64,
    pub texels_covered: u64,
    pub views_used: usize,
}
/// Working set for admission: atlas, weights, mask, pyramid, face slots,
/// projected vertices, one decoded image and one depth buffer.
pub fn work_bytes(m: &Mapping, mesh: &Mesh, views: &[View], p: &Policy) -> u64 {
    let texels = u64::from(m.width) * u64::from(m.height);
    let image = views
        .iter()
        .map(|v| u64::from(v.width) * u64::from(v.height) * 3)
        .max()
        .unwrap_or(0);
    texels * 10
        + mesh.triangles.len() as u64 * (12 + 8 * p.views_per_face as u64)
        + mesh.vertices.len() as u64 * 12
        + image
        + u64::from(p.depth_side).pow(2) * 4
        + (1 << 20)
}

struct Projector {
    r: [[f64; 3]; 3],
    oc: [f64; 3],
    camera: Camera,
    width: f64,
    height: f64,
}
impl Projector {
    fn new(v: &View, origin: [f64; 3]) -> Self {
        Self {
            r: v.camera.world_to_camera,
            oc: sub(origin, v.camera.center),
            camera: v.camera,
            width: f64::from(v.width),
            height: f64::from(v.height),
        }
    }
    /// COLMAP image coordinates (top-left pixel corner at 0) and camera Z.
    fn image(&self, p: [f64; 3]) -> Option<[f64; 3]> {
        let d = std::array::from_fn(|i| self.oc[i] + p[i]);
        let q = self.r.map(|row| dot(row, d));
        (q[2] > 1e-3 && q.iter().all(|v| v.is_finite())).then(|| {
            [
                self.camera.fx * q[0] / q[2] + self.camera.cx,
                self.camera.fy * q[1] / q[2] + self.camera.cy,
                q[2],
            ]
        })
    }
    fn ray(&self, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| self.oc[i] + p[i])
    }
}
fn edge(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
/// Visits integer pixel centres inside a screen triangle with barycentrics.
fn raster(
    t: [[f64; 2]; 3],
    width: usize,
    height: usize,
    centre: f64,
    mut f: impl FnMut(usize, usize, [f64; 3]),
) {
    let area = edge(t[0], t[1], t[2]);
    if !area.is_finite() || area.abs() < 1e-12 {
        return;
    }
    let lo = |k: usize| t.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min) - centre;
    let hi = |k: usize| t.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max) - centre;
    let (x0, x1) = (lo(0).ceil().max(0.), hi(0).floor().min(width as f64 - 1.));
    let (y0, y1) = (lo(1).ceil().max(0.), hi(1).floor().min(height as f64 - 1.));
    if !(x0 <= x1 && y0 <= y1) {
        return;
    }
    for y in y0 as usize..=y1 as usize {
        for x in x0 as usize..=x1 as usize {
            let p = [x as f64 + centre, y as f64 + centre];
            let w0 = edge(t[1], t[2], p) / area;
            let w1 = edge(t[2], t[0], p) / area;
            let w2 = 1. - w0 - w1;
            if w0 >= -1e-6 && w1 >= -1e-6 && w2 >= -1e-6 {
                f(x, y, [w0, w1, w2]);
            }
        }
    }
}
struct Depth {
    scale: f64,
    width: usize,
    height: usize,
    z: Vec<f32>,
    screen: Vec<[f64; 3]>,
}
impl Depth {
    fn render(
        &mut self,
        mesh: &Mesh,
        pr: &Projector,
        side: u32,
        stop: &mut impl FnMut() -> bool,
    ) -> Result<(), Error> {
        self.scale = (f64::from(side) / pr.width.max(pr.height)).min(1.);
        self.width = (pr.width * self.scale).ceil() as usize;
        self.height = (pr.height * self.scale).ceil() as usize;
        self.z.clear();
        self.z.resize(self.width * self.height, f32::INFINITY);
        self.screen.clear();
        for v in &mesh.vertices {
            self.screen
                .push(pr.image(v.xyz.map(f64::from)).map_or([f64::NAN; 3], |q| {
                    [q[0] * self.scale, q[1] * self.scale, q[2]]
                }));
        }
        for (i, t) in mesh.triangles.iter().enumerate() {
            if i % 65536 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let s = t.map(|v| self.screen[v as usize]);
            if s.iter().any(|p| p[0].is_nan()) {
                continue;
            }
            let (w, z) = (self.width, &mut self.z);
            raster(s.map(|p| [p[0], p[1]]), w, self.height, 0.5, |x, y, b| {
                let inv = b[0] / s[0][2] + b[1] / s[1][2] + b[2] / s[2][2];
                let d = (1. / inv) as f32;
                let cell = &mut z[y * w + x];
                if d < *cell {
                    *cell = d;
                }
            });
        }
        Ok(())
    }
    /// Occlusion tolerance covers the coarse buffer resolution and slopes.
    fn visible(&self, q: [f64; 3]) -> bool {
        let (x, y) = (q[0] * self.scale, q[1] * self.scale);
        if !(x >= 0. && y >= 0.) {
            return false;
        }
        let (x, y) = (x as usize, y as usize);
        x < self.width
            && y < self.height
            && q[2] <= f64::from(self.z[y * self.width + x]) * 1.005 + 0.1
    }
}
fn bilinear(rgb: &[u8], w: usize, h: usize, u: f64, v: f64) -> Option<[f64; 3]> {
    // COLMAP pixel centres sit at +0.5.
    let (u, v) = (u - 0.5, v - 0.5);
    if !(u >= 0. && v >= 0. && u < (w - 1) as f64 && v < (h - 1) as f64) {
        return None;
    }
    let (x, y) = (u as usize, v as usize);
    let (fx, fy) = (u - x as f64, v - y as f64);
    let at = |x: usize, y: usize, k: usize| f64::from(rgb[(y * w + x) * 3 + k]);
    Some(std::array::from_fn(|k| {
        at(x, y, k) * (1. - fx) * (1. - fy)
            + at(x + 1, y, k) * fx * (1. - fy)
            + at(x, y + 1, k) * (1. - fx) * fy
            + at(x + 1, y + 1, k) * fx * fy
    }))
}

/// `load(i)` returns the RGB raster of view `i` (exactly width*height*3 bytes).
pub fn bake(
    mesh: &Mesh,
    mapping: &Mapping,
    views: &[View],
    mut load: impl FnMut(usize) -> Result<Vec<u8>, Error>,
    p: Policy,
    mut stop: impl FnMut() -> bool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Baked, Error> {
    let k = p.views_per_face;
    if !mapping.valid()
        || mesh.triangles.is_empty()
        || views.is_empty()
        || views.len() > 4096
        || !(1..=8).contains(&k)
        || !(0. ..1.).contains(&p.min_cos)
        || !(64..=4096).contains(&p.depth_side)
        || views
            .iter()
            .any(|v| v.width < 2 || v.height < 2 || !v.camera.valid())
        || mesh
            .triangles
            .iter()
            .any(|t| t.iter().any(|&i| i as usize >= mesh.vertices.len()))
    {
        return Err(Error::Invalid);
    }
    if work_bytes(mapping, mesh, views, &p) > p.max_work_bytes {
        return Err(Error::Limit);
    }
    let (aw, ah) = (mapping.width as usize, mapping.height as usize);
    let pos: Vec<[f64; 3]> = mesh.vertices.iter().map(|v| v.xyz.map(f64::from)).collect();
    let normals: Vec<[f64; 3]> = mesh
        .triangles
        .iter()
        .map(|t| {
            let n = cross(
                sub(pos[t[1] as usize], pos[t[0] as usize]),
                sub(pos[t[2] as usize], pos[t[0] as usize]),
            );
            let l = norm(n);
            if l > 0. && l.is_finite() {
                n.map(|v| v / l)
            } else {
                [0.; 3]
            }
        })
        .collect();
    let uv_tri = |t: &[u32; 3]| t.map(|i| mapping.pixel(pos[i as usize][0], pos[i as usize][1]));
    let mut inside = vec![false; aw * ah];
    // Faces without planar area (vertical walls) occlude but own no texels.
    let mut textured = vec![false; mesh.triangles.len()];
    for (i, t) in mesh.triangles.iter().enumerate() {
        if i % 65536 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let q = uv_tri(t);
        textured[i] = edge(q[0], q[1], q[2]).abs() > 1e-9;
        raster(q, aw, ah, 0., |x, y, _| inside[y * aw + x] = true);
    }
    let total = views.len() as u64 * 2;
    // Pass 1: best views per face by angle and resolution, centroid visible.
    let mut best = vec![(0f32, u32::MAX); mesh.triangles.len() * k];
    let mut depth = Depth {
        scale: 1.,
        width: 0,
        height: 0,
        z: Vec::new(),
        screen: Vec::new(),
    };
    for (vi, v) in views.iter().enumerate() {
        let pr = Projector::new(v, mesh.origin);
        depth.render(mesh, &pr, p.depth_side, &mut stop)?;
        for (f, t) in mesh.triangles.iter().enumerate() {
            if !textured[f] {
                continue;
            }
            let c: [f64; 3] = std::array::from_fn(|i| {
                (pos[t[0] as usize][i] + pos[t[1] as usize][i] + pos[t[2] as usize][i]) / 3.
            });
            let Some(q) = pr.image(c) else { continue };
            let ray = pr.ray(c);
            let cos = -dot(normals[f], ray) / norm(ray);
            if cos <= p.min_cos
                || q[0] < 0.
                || q[1] < 0.
                || q[0] > pr.width
                || q[1] > pr.height
                || !depth.visible(q)
            {
                continue;
            }
            let score = (cos * v.camera.fx / q[2]) as f32;
            if let Some(slot) = best[f * k..f * k + k]
                .iter_mut()
                .min_by(|a, b| a.0.total_cmp(&b.0))
            {
                if score > slot.0 {
                    *slot = (score, vi as u32);
                }
            }
        }
        progress(vi as u64 + 1, total);
    }
    let mut per_view = vec![Vec::<(u32, f32)>::new(); views.len()];
    for (f, slots) in best.chunks_exact(k).enumerate() {
        for &(score, vi) in slots {
            if vi != u32::MAX {
                per_view[vi as usize].push((f as u32, score));
            }
        }
    }
    drop(best);
    // Pass 2: stream one decoded view at a time into a running weighted mean.
    let mut rgb = vec![128u8; aw * ah * 3];
    let mut weight = vec![0f32; aw * ah];
    let mut views_used = 0usize;
    for (vi, faces) in per_view.iter().enumerate() {
        progress(views.len() as u64 + vi as u64 + 1, total);
        if faces.is_empty() {
            continue;
        }
        let v = &views[vi];
        let (w, h) = (v.width as usize, v.height as usize);
        let image = load(vi)?;
        if image.len() != w * h * 3 {
            return Err(Error::Source);
        }
        let pr = Projector::new(v, mesh.origin);
        depth.render(mesh, &pr, p.depth_side, &mut stop)?;
        views_used += 1;
        for (n, &(f, score)) in faces.iter().enumerate() {
            if n % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let t = mesh.triangles[f as usize];
            let z = t.map(|i| pos[i as usize][2]);
            let sample_weight = score * score;
            raster(uv_tri(&t), aw, ah, 0., |x, y, b| {
                let point = [
                    mapping.min_x + (x as f64 + 0.5) * mapping.texel_m,
                    mapping.max_y - (y as f64 + 0.5) * mapping.texel_m,
                    b[0] * z[0] + b[1] * z[1] + b[2] * z[2],
                ];
                let Some(q) = pr.image(point) else { return };
                if !depth.visible(q) {
                    return;
                }
                let Some(c) = bilinear(&image, w, h, q[0], q[1]) else {
                    return;
                };
                let i = y * aw + x;
                let total = weight[i] + sample_weight;
                let a = f64::from(sample_weight / total);
                for k in 0..3 {
                    let old = f64::from(rgb[i * 3 + k]);
                    rgb[i * 3 + k] = (old + (c[k] - old) * a).round().clamp(0., 255.) as u8;
                }
                weight[i] = total;
            });
        }
    }
    let texels_inside = inside.iter().filter(|&&v| v).count() as u64;
    let texels_covered = inside
        .iter()
        .zip(&weight)
        .filter(|(i, w)| **i && **w > 0.)
        .count() as u64;
    drop(inside);
    push_pull(&mut rgb, &weight, aw, ah, &mut stop)?;
    Ok(Baked {
        rgb,
        texels_inside,
        texels_covered,
        views_used,
    })
}
/// Coverage-weighted pyramid down, parent colour up into unknown texels.
fn push_pull(
    rgb: &mut [u8],
    weight: &[f32],
    w: usize,
    h: usize,
    stop: &mut impl FnMut() -> bool,
) -> Result<(), Error> {
    let mut levels: Vec<(usize, usize, Vec<[u8; 4]>)> = Vec::new();
    let (mut pw, mut ph) = (w, h);
    while pw > 1 || ph > 1 {
        if stop() {
            return Err(Error::Cancelled);
        }
        let (nw, nh) = (pw.div_ceil(2), ph.div_ceil(2));
        let mut next = vec![[0u8; 4]; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let (mut sum, mut cov) = ([0u32; 3], 0u32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = (2 * x + dx, 2 * y + dy);
                    if sx >= pw || sy >= ph {
                        continue;
                    }
                    let c = match levels.last() {
                        None => {
                            let i = sy * w + sx;
                            if weight[i] > 0. {
                                [rgb[i * 3], rgb[i * 3 + 1], rgb[i * 3 + 2], 255]
                            } else {
                                [0; 4]
                            }
                        }
                        Some((lw, _, l)) => l[sy * lw + sx],
                    };
                    let a = u32::from(c[3]);
                    for k in 0..3 {
                        sum[k] += u32::from(c[k]) * a;
                    }
                    cov += a;
                }
                if cov > 0 {
                    next[y * nw + x] = [
                        (sum[0] / cov) as u8,
                        (sum[1] / cov) as u8,
                        (sum[2] / cov) as u8,
                        (cov / 4).max(1) as u8,
                    ];
                }
            }
        }
        levels.push((nw, nh, next));
        (pw, ph) = (nw, nh);
    }
    for l in (0..levels.len().saturating_sub(1)).rev() {
        let (lo, hi) = levels.split_at_mut(l + 1);
        let (cw, ch, cur) = &mut lo[l];
        let (parent_w, _, parent) = &hi[0];
        for y in 0..*ch {
            for x in 0..*cw {
                let c = &mut cur[y * *cw + x];
                if c[3] == 0 {
                    let q = parent[(y / 2) * parent_w + x / 2];
                    if q[3] > 0 {
                        *c = [q[0], q[1], q[2], 1];
                    }
                }
            }
        }
    }
    if let Some((lw, _, first)) = levels.first() {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let q = first[(y / 2) * lw + x / 2];
                if weight[i] <= 0. && q[3] > 0 {
                    rgb[i * 3..i * 3 + 3].copy_from_slice(&q[..3]);
                }
            }
        }
    }
    Ok(())
}
#[cfg(test)]
pub(crate) mod tests {
    use super::super::mesh::Vertex;
    use super::*;
    pub(crate) const ORIGIN: [f64; 3] = [500000., 1200000., 0.];
    pub(crate) fn scene(wall: bool) -> Mesh {
        let v = |x: f32, y: f32, z: f32| Vertex {
            xyz: [x, y, z],
            uv: [0.; 2],
        };
        let mut m = Mesh {
            origin: ORIGIN,
            vertices: vec![
                v(0., -10., 0.),
                v(10., -10., 0.),
                v(10., 0., 0.),
                v(0., 0., 0.),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        // A vertical wall has no planar texels but still occludes in depth.
        let z = if wall { 15. } else { 0.5 };
        m.vertices.extend([
            v(12., -10., 0.),
            v(12., 0., 0.),
            v(12., 0., z),
            v(12., -10., z),
        ]);
        m.triangles.extend([[4, 5, 6], [4, 6, 7]]);
        m
    }
    pub(crate) fn top() -> View {
        View {
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
                center: [ORIGIN[0] + 5., ORIGIN[1] - 5., 20.],
                fx: 64.,
                fy: 64.,
                cx: 32.,
                cy: 32.,
            },
            width: 64,
            height: 64,
        }
    }
    fn side() -> View {
        let a = (10f64 / 25.).atan();
        let (s, c) = a.sin_cos();
        View {
            camera: Camera {
                world_to_camera: [[0., 1., 0.], [s, 0., -c], [-c, 0., -s]],
                center: [ORIGIN[0] + 30., ORIGIN[1] - 5., 10.],
                fx: 64.,
                fy: 64.,
                cx: 32.,
                cy: 32.,
            },
            width: 64,
            height: 64,
        }
    }
    /// Red west half, blue east half, in the overhead camera's image.
    pub(crate) fn top_image() -> Vec<u8> {
        (0..64 * 64)
            .flat_map(|i| {
                if i % 64 < 32 {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                }
            })
            .collect()
    }
    fn policy() -> Policy {
        Policy {
            views_per_face: 4,
            min_cos: 0.1,
            depth_side: 64,
            max_work_bytes: 1 << 26,
        }
    }
    fn run(wall: bool) -> (Mapping, Baked) {
        let m = scene(wall);
        let map = Mapping::new(&m, 64).unwrap();
        let green = [0u8, 255, 0].repeat(64 * 64);
        let q = bake(
            &m,
            &map,
            &[top(), side()],
            |i| Ok(if i == 0 { top_image() } else { green.clone() }),
            policy(),
            || false,
            |_, _| {},
        )
        .unwrap();
        (map, q)
    }
    #[test]
    fn mapping_covers_mesh_with_margin() {
        let mut m = scene(true);
        let map = Mapping::new(&m, 64).unwrap();
        assert_eq!(map.width, 64);
        assert!((54..=55).contains(&map.height));
        assert!((map.texel_m - 0.2).abs() < 1e-12);
        map.apply(&mut m).unwrap();
        assert!(m
            .vertices
            .iter()
            .flat_map(|v| v.uv)
            .all(|u| u > 0. && u < 1.));
    }
    #[test]
    fn bakes_source_colours_and_rejects_occluded_view() {
        let (map, q) = run(true);
        let at = |x: f64, y: f64| {
            let [px, py] = map.pixel(x, y).map(|v| v.round() as usize);
            let i = (py * map.width as usize + px) * 3;
            [q.rgb[i], q.rgb[i + 1], q.rgb[i + 2]]
        };
        assert_eq!(at(2., -5.), [255, 0, 0]);
        assert_eq!(at(8., -5.), [0, 0, 255]);
        assert_eq!(q.views_used, 1);
        assert!(q.texels_covered > 2000 && q.texels_covered == q.texels_inside);
        // Without the wall, the oblique green view is visible and blends in.
        let (map, q) = run(false);
        let [px, py] = map.pixel(2., -5.).map(|v| v.round() as usize);
        assert!(q.rgb[(py * map.width as usize + px) * 3 + 1] > 0);
        assert_eq!(q.views_used, 2);
    }
    #[test]
    fn inpaints_unseen_texels_and_bounds_work() {
        let m = scene(true);
        let map = Mapping::new(&m, 64).unwrap();
        let mut far = top();
        far.camera.center[0] += 1000.;
        let q = bake(
            &m,
            &map,
            &[top(), far],
            |_| Ok(top_image()),
            policy(),
            || false,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(q.views_used, 1);
        assert!(q.rgb.chunks_exact(3).all(|c| c != [128, 128, 128]));
        let tight = Policy {
            max_work_bytes: 1000,
            ..policy()
        };
        let err = bake(
            &m,
            &map,
            &[top()],
            |_| Ok(top_image()),
            tight,
            || false,
            |_, _| {},
        );
        assert!(matches!(err, Err(Error::Limit)));
        let err = bake(
            &m,
            &map,
            &[top()],
            |_| Ok(top_image()),
            policy(),
            || true,
            |_, _| {},
        );
        assert!(matches!(err, Err(Error::Cancelled)));
    }
}
