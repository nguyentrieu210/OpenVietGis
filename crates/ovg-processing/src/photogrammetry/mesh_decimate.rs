//! Quadric-error edge collapse to a triangle target (Garland-Heckbert).
//! Open-boundary and non-manifold vertices never move, so adjacent tiles cut
//! from one mesh stay crack-free. Collapses that flip, degenerate or pinch
//! faces are refused. UVs follow the kept vertex; planar UVs are recomputed
//! by the caller, so moved vertices stay inside the input XY bounds that the
//! caller's planar mapping covers.
use super::mesh::{Mesh, Vertex};
use super::vector::{cross, dot, norm, sub};
use std::{cmp::Ordering, collections::BinaryHeap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub target_triangles: usize,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_work_bytes: u64,
}
pub struct Decimated {
    pub mesh: Mesh,
    /// Upper bound of a moved vertex's distance to the planes of the
    /// original faces merged into it: sqrt of their summed squared distances.
    pub max_error_m: f64,
}
/// Conservative working-set estimate used by callers to admit a job.
pub fn work_bytes(vertices: usize, triangles: usize) -> u64 {
    vertices as u64 * 168 + triangles as u64 * 96 + 65536
}

struct Candidate {
    cost: f64,
    u: u32,
    v: u32,
    su: u32,
    sv: u32,
}
impl PartialEq for Candidate {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Candidate {
    // Min-heap on cost; ties broken by vertex ids for deterministic output.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost
            .total_cmp(&self.cost)
            .then(o.u.cmp(&self.u))
            .then(o.v.cmp(&self.v))
    }
}

type Quadric = [f64; 10];
fn plane_quadric(n: [f64; 3], d: f64) -> Quadric {
    let p = [n[0], n[1], n[2], d];
    let mut q = [0.; 10];
    let mut k = 0;
    for i in 0..4 {
        for j in i..4 {
            q[k] = p[i] * p[j];
            k += 1;
        }
    }
    q
}
fn eval(q: &Quadric, v: [f64; 3]) -> f64 {
    let [x, y, z] = v;
    (q[0] * x * x
        + 2. * q[1] * x * y
        + 2. * q[2] * x * z
        + 2. * q[3] * x
        + q[4] * y * y
        + 2. * q[5] * y * z
        + 2. * q[6] * y
        + q[7] * z * z
        + 2. * q[8] * z
        + q[9])
        .max(0.)
}
fn optimum(q: &Quadric) -> Option<[f64; 3]> {
    let a = [[q[0], q[1], q[2]], [q[1], q[4], q[5]], [q[2], q[5], q[7]]];
    let b = [-q[3], -q[6], -q[8]];
    let det3 = |m: [[f64; 3]; 3]| dot(m[0], cross(m[1], m[2]));
    let det = det3(a);
    let scale = (q[0] + q[4] + q[7]).powi(3);
    // Planar or cylindrical neighbourhoods have no unique optimum.
    if !det.is_finite() || scale.is_nan() || scale <= 0. || det.abs() <= scale * 1e-9 {
        return None;
    }
    let x: [f64; 3] = std::array::from_fn(|i| {
        let mut m = a;
        for r in 0..3 {
            m[r][i] = b[r];
        }
        det3(m) / det
    });
    x.iter().all(|v| v.is_finite()).then_some(x)
}
fn face_normal(p: [[f64; 3]; 3]) -> [f64; 3] {
    cross(sub(p[1], p[0]), sub(p[2], p[0]))
}

struct State {
    pos: Vec<[f64; 3]>,
    uv: Vec<[f32; 2]>,
    quadric: Vec<Quadric>,
    locked: Vec<bool>,
    stamp: Vec<u32>,
    vfaces: Vec<Vec<u32>>,
    faces: Vec<[u32; 3]>,
    alive: Vec<bool>,
    /// Input XY bounds: min x, min y, max x, max y.
    bounds: [f64; 4],
}
impl State {
    fn neighbours(&self, v: u32, out: &mut Vec<u32>) {
        out.clear();
        for &f in &self.vfaces[v as usize] {
            if self.alive[f as usize] {
                out.extend(self.faces[f as usize].iter().copied().filter(|&x| x != v));
            }
        }
        out.sort_unstable();
        out.dedup();
    }
    /// Returns cost, kept vertex and target position; None if never collapsible.
    fn plan(&self, u: u32, v: u32) -> Option<(f64, u32, [f64; 3])> {
        let (a, b) = (u as usize, v as usize);
        if self.locked[a] && self.locked[b] {
            return None;
        }
        let mut q = self.quadric[a];
        for i in 0..10 {
            q[i] += self.quadric[b][i];
        }
        let (pa, pb) = (self.pos[a], self.pos[b]);
        let len2 = dot(sub(pa, pb), sub(pa, pb));
        let (keep, target) = if self.locked[a] {
            (u, pa)
        } else if self.locked[b] {
            (v, pb)
        } else {
            let mid = std::array::from_fn(|i| (pa[i] + pb[i]) * 0.5);
            let [x0, y0, x1, y1] = self.bounds;
            // A steep rim can put the optimum past the DSM border, off the texture.
            let best = optimum(&q)
                .filter(|x| {
                    dot(sub(*x, mid), sub(*x, mid)) <= 4. * len2
                        && (x0..=x1).contains(&x[0])
                        && (y0..=y1).contains(&x[1])
                })
                .unwrap_or_else(|| {
                    [pa, pb, mid]
                        .into_iter()
                        .min_by(|x, y| eval(&q, *x).total_cmp(&eval(&q, *y)))
                        .unwrap_or(mid)
                });
            (u, best)
        };
        // Small length term keeps flat regions isotropic instead of arbitrary.
        let cost = eval(&q, target) + 1e-4 * len2;
        cost.is_finite().then_some((cost, keep, target))
    }
}

pub fn decimate(
    input: &Mesh,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Decimated, Error> {
    let nv = input.vertices.len();
    let nt = input.triangles.len();
    if nv < 3 || nt == 0 || p.target_triangles == 0 || !input.origin.iter().all(|v| v.is_finite()) {
        return Err(Error::Invalid);
    }
    if nv > p.max_vertices.min(4_000_000)
        || nt > p.max_triangles.min(8_000_000)
        || work_bytes(nv, nt) > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut s = State {
        pos: Vec::with_capacity(nv),
        uv: Vec::with_capacity(nv),
        quadric: vec![[0.; 10]; nv],
        locked: vec![false; nv],
        stamp: vec![0; nv],
        vfaces: vec![Vec::new(); nv],
        faces: input.triangles.clone(),
        alive: vec![true; nt],
        bounds: [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
    };
    for v in &input.vertices {
        if !v.xyz.iter().chain(v.uv.iter()).all(|x| x.is_finite()) {
            return Err(Error::Invalid);
        }
        let p = v.xyz.map(f64::from);
        let b = &mut s.bounds;
        *b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
        s.pos.push(p);
        s.uv.push(v.uv);
    }
    for (i, t) in input.triangles.iter().enumerate() {
        if i % 65536 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if t.iter().any(|&v| v as usize >= nv) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            return Err(Error::Invalid);
        }
        for &v in t {
            s.vfaces[v as usize].push(i as u32);
        }
        let n = face_normal(t.map(|v| s.pos[v as usize]));
        let len = norm(n);
        if len.is_finite() && len > 0. {
            let n = n.map(|x| x / len);
            let q = plane_quadric(n, -dot(n, s.pos[t[0] as usize]));
            for &v in t {
                for k in 0..10 {
                    s.quadric[v as usize][k] += q[k];
                }
            }
        }
    }
    // An edge used by exactly one face is open; more than two is non-manifold.
    let mut heap = BinaryHeap::new();
    for (i, t) in input.triangles.iter().enumerate() {
        if i % 65536 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let shared = s.vfaces[a as usize]
                .iter()
                .filter(|&&f| s.faces[f as usize].contains(&b))
                .count();
            if shared != 2 {
                s.locked[a as usize] = true;
                s.locked[b as usize] = true;
            }
        }
    }
    for t in &input.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if a < b {
                if let Some((cost, _, _)) = s.plan(a, b) {
                    heap.push(Candidate {
                        cost,
                        u: a,
                        v: b,
                        su: 0,
                        sv: 0,
                    });
                }
            }
        }
    }
    let mut faces_left = nt;
    let mut max_cost = 0f64;
    let (mut nu, mut nw, mut shared) = (Vec::new(), Vec::new(), Vec::new());
    let mut collapses = 0usize;
    while faces_left > p.target_triangles {
        let Some(c) = heap.pop() else { break };
        let (u, v) = (c.u as usize, c.v as usize);
        if s.stamp[u] != c.su
            || s.stamp[v] != c.sv
            || s.vfaces[u].is_empty()
            || s.vfaces[v].is_empty()
        {
            continue;
        }
        collapses += 1;
        if collapses % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let Some((_, keep, target)) = s.plan(c.u, c.v) else {
            continue;
        };
        let drop = if keep == c.u { c.v } else { c.u };
        shared.clear();
        shared.extend(
            s.vfaces[u]
                .iter()
                .copied()
                .filter(|&f| s.alive[f as usize] && s.faces[f as usize].contains(&c.v)),
        );
        if shared.is_empty() {
            continue;
        }
        // Link condition: the only common neighbours are the opposite corners
        // of the faces being removed; otherwise the collapse pinches the surface.
        s.neighbours(c.u, &mut nu);
        s.neighbours(c.v, &mut nw);
        let common = nu.iter().filter(|x| nw.binary_search(x).is_ok()).count();
        if common != shared.len() {
            continue;
        }
        let mut ok = true;
        for &x in [c.u, c.v].iter() {
            for &f in &s.vfaces[x as usize] {
                let t = s.faces[f as usize];
                if !s.alive[f as usize] || shared.contains(&f) {
                    continue;
                }
                let old = t.map(|i| s.pos[i as usize]);
                let new = t.map(|i| {
                    if i == c.u || i == c.v {
                        target
                    } else {
                        s.pos[i as usize]
                    }
                });
                let (n0, n1) = (face_normal(old), face_normal(new));
                let (l0, l1) = (norm(n0), norm(n1));
                if !(l1 > 0. && l1.is_finite()) || dot(n0, n1) <= 0.2 * l0 * l1 {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok {
            continue;
        }
        let (k, d) = (keep as usize, drop as usize);
        for &f in &shared {
            s.alive[f as usize] = false;
            faces_left -= 1;
        }
        let moved = std::mem::take(&mut s.vfaces[d]);
        for f in moved {
            if s.alive[f as usize] {
                for x in &mut s.faces[f as usize] {
                    if *x == drop {
                        *x = keep;
                    }
                }
                s.vfaces[k].push(f);
            }
        }
        let alive = &s.alive;
        s.vfaces[k].retain(|&f| alive[f as usize]);
        s.pos[k] = target;
        for i in 0..10 {
            s.quadric[k][i] += s.quadric[d][i];
        }
        s.stamp[k] = s.stamp[k].wrapping_add(1);
        s.stamp[d] = s.stamp[d].wrapping_add(1);
        max_cost = max_cost.max(eval(&s.quadric[k], target));
        s.neighbours(keep, &mut nu);
        for &n in &nu {
            let (a, b) = (keep.min(n), keep.max(n));
            if let Some((cost, _, _)) = s.plan(a, b) {
                heap.push(Candidate {
                    cost,
                    u: a,
                    v: b,
                    su: s.stamp[a as usize],
                    sv: s.stamp[b as usize],
                });
            }
        }
    }
    drop(heap);
    let mut remap = vec![u32::MAX; nv];
    let mut mesh = Mesh {
        origin: input.origin,
        vertices: Vec::new(),
        triangles: Vec::with_capacity(faces_left),
    };
    for (f, t) in s.faces.iter().enumerate() {
        if !s.alive[f] {
            continue;
        }
        let t = t.map(|v| {
            let v = v as usize;
            if remap[v] == u32::MAX {
                remap[v] = mesh.vertices.len() as u32;
                mesh.vertices.push(Vertex {
                    xyz: s.pos[v].map(|x| x as f32),
                    uv: s.uv[v],
                });
            }
            remap[v]
        });
        mesh.triangles.push(t);
    }
    if mesh.triangles.is_empty() || stop() {
        return Err(if mesh.triangles.is_empty() {
            Error::Invalid
        } else {
            Error::Cancelled
        });
    }
    Ok(Decimated {
        mesh,
        max_error_m: max_cost.sqrt(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{mesh::terrain, model_texture::Mapping, ortho::Grid};
    use super::*;
    fn surface(n: u32, wave: f32) -> Mesh {
        let g = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: n,
            height: n,
        };
        let z: Vec<f32> = (0..n * n)
            .map(|i| ((i % n) as f32 * 0.3).sin() * wave + ((i / n) as f32 * 0.2).cos() * wave)
            .collect();
        terrain(g, &z, 0., 1 << 20, 1 << 21, 1e4).unwrap()
    }
    fn policy(target: usize) -> Policy {
        Policy {
            target_triangles: target,
            max_vertices: 1 << 20,
            max_triangles: 1 << 21,
            max_work_bytes: 1 << 30,
        }
    }
    fn boundary(m: &Mesh) -> Vec<[u32; 2]> {
        let mut e = std::collections::BTreeMap::<(u32, u32), u8>::new();
        for t in &m.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *e.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let mut out: Vec<[u32; 2]> = e
            .into_iter()
            .filter(|(_, n)| *n == 1)
            .map(|(k, _)| [k.0, k.1])
            .collect();
        out.sort_unstable();
        out
    }
    fn positions(m: &Mesh, ids: &[[u32; 2]]) -> Vec<[i64; 3]> {
        let mut p: Vec<_> = ids
            .iter()
            .flatten()
            .map(|&i| {
                m.vertices[i as usize]
                    .xyz
                    .map(|v| (v * 1000.).round() as i64)
            })
            .collect();
        p.sort_unstable();
        p.dedup();
        p
    }
    #[test]
    fn reaches_target_keeps_boundary_and_orientation() {
        let m = surface(40, 1.5);
        let before = boundary(&m);
        let q = decimate(&m, policy(600), || false).unwrap();
        let n = q.mesh.triangles.len();
        assert!((570..=630).contains(&n), "{n}");
        assert_eq!(
            positions(&m, &before),
            positions(&q.mesh, &boundary(&q.mesh))
        );
        for t in &q.mesh.triangles {
            let p = t.map(|i| q.mesh.vertices[i as usize].xyz.map(f64::from));
            let normal = face_normal(p);
            assert!(normal[2] > 0., "flipped face {normal:?}");
        }
        assert!(q.max_error_m.is_finite() && q.max_error_m > 0.);
    }
    #[test]
    fn flat_plane_collapses_exactly_and_respects_cancel() {
        let m = surface(20, 0.);
        let q = decimate(&m, policy(100), || false).unwrap();
        assert!(q.mesh.triangles.len() <= 105);
        assert!(q.mesh.vertices.iter().all(|v| v.xyz[2].abs() < 1e-5));
        assert!(q.max_error_m < 1e-3);
        assert_eq!(
            decimate(&m, policy(100), || true).err(),
            Some(Error::Cancelled)
        );
        assert_eq!(
            decimate(
                &m,
                Policy {
                    max_work_bytes: 10,
                    ..policy(100)
                },
                || false
            )
            .err(),
            Some(Error::Limit)
        );
    }
    #[test]
    fn moved_vertices_stay_inside_the_textured_footprint() {
        // A 30 m block two cells from the west border once pulled an optimum
        // 2.7 m past it, off the planar texture of the source model.
        let n = 8u32;
        let z: Vec<f32> = (0..n * n)
            .map(|i| {
                let (x, y) = (i % n, i / n);
                if (2..4).contains(&x) && (3..6).contains(&y) {
                    28. + x as f32
                } else {
                    0.
                }
            })
            .collect();
        let g = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: n,
            height: n,
        };
        let m = terrain(g, &z, 0., 1 << 20, 1 << 21, 1e4).unwrap();
        let mut q = decimate(&m, policy(10), || false).unwrap().mesh;
        assert!(q
            .vertices
            .iter()
            .all(|v| (0.5..=7.5).contains(&v.xyz[0]) && (-7.5..=-0.5).contains(&v.xyz[1])));
        Mapping::new(&m, 8192).unwrap().apply(&mut q).unwrap();
    }
}
