//! Bounded conservative vertex clustering. Boundary and feature-edge vertices
//! are fixed. Optional quadric-guided representatives; no certified Hausdorff/topology guarantee.
use super::mesh::{Mesh, Vertex};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Unsafe,
    Empty,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub cell_size: f64,
    pub max_displacement: f64,
    pub max_uv_delta: f64,
    pub min_normal_cos: f64,
    pub feature_normal_cos: f64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_work_bytes: u64,
}
#[derive(Debug)]
pub struct Reduced {
    pub mesh: Mesh,
    pub input_vertices: usize,
    pub input_triangles: usize,
    pub max_vertex_displacement: f64,
    pub collapsed_triangles: usize,
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn norm(a: [f64; 3]) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn normal(a: Vertex, b: Vertex, c: Vertex) -> Option<[f64; 3]> {
    let u = sub(b.xyz.map(f64::from), a.xyz.map(f64::from));
    let v = sub(c.xyz.map(f64::from), a.xyz.map(f64::from));
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let d = norm(n);
    (d.is_finite() && d > 0.).then(|| n.map(|v| v / d))
}
fn edge(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}
#[derive(Clone, Copy)]
struct Edge {
    count: u8,
    normal: [f64; 3],
    direction: bool,
    sharp: bool,
}
#[derive(Default)]
struct Cell {
    sum: [f64; 3],
    uv: [f64; 2],
    count: u64,
    id: Option<u32>,
    quad: [f64; 10],
}
fn quad_add(q: &mut [f64; 10], p: [f64; 4]) {
    let mut k = 0;
    for i in 0..4 {
        for j in i..4 {
            q[k] += p[i] * p[j];
            k += 1;
        }
    }
}
fn quad_eval(q: [f64; 10], v: [f64; 3]) -> f64 {
    let p = [v[0], v[1], v[2], 1.];
    let mut k = 0;
    let mut s = 0.;
    for i in 0..4 {
        for j in i..4 {
            s += q[k] * p[i] * p[j] * if i == j { 1. } else { 2. };
            k += 1;
        }
    }
    s.max(0.)
}
// Minimize plane quadrics with a small centroid regularizer. Singular planar
// neighborhoods retain their unconstrained tangential centroid.
fn quad_opt(q: [f64; 10], center: [f64; 3]) -> [f64; 3] {
    let lambda = (q[0] + q[4] + q[7]) * 1e-8;
    if !lambda.is_finite() || lambda <= 0. {
        return center;
    }
    let mut a = [
        [q[0] + lambda, q[1], q[2], -q[3] + lambda * center[0]],
        [q[1], q[4] + lambda, q[5], -q[6] + lambda * center[1]],
        [q[2], q[5], q[7] + lambda, -q[8] + lambda * center[2]],
    ];
    for k in 0..3 {
        let mut i = k;
        for j in k + 1..3 {
            if a[j][k].abs() > a[i][k].abs() {
                i = j;
            }
        }
        a.swap(i, k);
        let d = a[k][k];
        if !d.is_finite() || d.abs() < lambda * 1e-8 {
            return center;
        }
        for j in k..4 {
            a[k][j] /= d;
        }
        let row = a[k];
        for i in 0..3 {
            if i != k {
                let d = a[i][k];
                for j in k..4 {
                    a[i][j] -= d * row[j];
                }
            }
        }
    }
    let x = [a[0][3], a[1][3], a[2][3]];
    if x.iter().all(|v| v.is_finite()) && quad_eval(q, x) <= quad_eval(q, center) + 1e-12 {
        x
    } else {
        center
    }
}
fn key(v: Vertex, size: f64) -> Result<[i64; 3], Error> {
    let mut a = [0; 3];
    for i in 0..3 {
        let q = (f64::from(v.xyz[i]) / size).floor();
        if !q.is_finite() || q.abs() > 1e12 {
            return Err(Error::Limit);
        }
        a[i] = q as i64;
    }
    Ok(a)
}
pub fn reduce(input: &Mesh, p: Policy, stop: impl FnMut() -> bool) -> Result<Reduced, Error> {
    reduce_inner(input, p, false, stop)
}
/// QEM-guided connected clustering, not iterative priority-queue edge collapse.
pub fn reduce_qem(input: &Mesh, p: Policy, stop: impl FnMut() -> bool) -> Result<Reduced, Error> {
    reduce_inner(input, p, true, stop)
}
fn reduce_inner(
    input: &Mesh,
    p: Policy,
    qem: bool,
    mut stop: impl FnMut() -> bool,
) -> Result<Reduced, Error> {
    let nv = input.vertices.len();
    let nt = input.triangles.len();
    if nv == 0
        || nt == 0
        || !input.origin.iter().all(|v| v.is_finite())
        || !p.cell_size.is_finite()
        || p.cell_size <= 0.
        || !p.max_displacement.is_finite()
        || p.max_displacement <= 0.
        || !p.max_uv_delta.is_finite()
        || p.max_uv_delta < 0.
        || !p.min_normal_cos.is_finite()
        || !(0. ..=1.).contains(&p.min_normal_cos)
        || !p.feature_normal_cos.is_finite()
        || !(-1. ..=1.).contains(&p.feature_normal_cos)
    {
        return Err(Error::Invalid);
    }
    if nv > p.max_vertices.min(4_000_000)
        || nt > p.max_triangles.min(8_000_000)
        || nv as u64 * 512 + nt as u64 * 768 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    for v in &input.vertices {
        if !v.xyz.iter().all(|x| x.is_finite())
            || !v.uv.iter().all(|x| x.is_finite() && (0. ..=1.).contains(x))
        {
            return Err(Error::Invalid);
        }
    }
    let mut edges = BTreeMap::<(u32, u32), Edge>::new();
    let mut normals = Vec::with_capacity(nt);
    let mut faces = BTreeSet::new();
    for (i, &t) in input.triangles.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if t.iter().any(|&i| i as usize >= nv) {
            return Err(Error::Invalid);
        }
        let mut face = t;
        face.sort_unstable();
        if !faces.insert(face) {
            return Err(Error::Invalid);
        }
        let [a, b, c] = t.map(|i| input.vertices[i as usize]);
        let n = normal(a, b, c).ok_or(Error::Invalid)?;
        normals.push(n);
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = edges.entry(edge(a, b)).or_insert(Edge {
                count: 0,
                normal: n,
                direction: a < b,
                sharp: false,
            });
            if e.count >= 2 || e.count == 1 && e.direction == (a < b) {
                return Err(Error::Unsafe);
            }
            if e.count == 1 && dot(e.normal, n) < p.feature_normal_cos {
                e.sharp = true;
            }
            e.count += 1;
        }
    }
    let mut locked = vec![false; nv];
    for (&(a, b), e) in &edges {
        if e.count == 1 || e.sharp {
            locked[a as usize] = true;
            locked[b as usize] = true;
        }
    }
    // No merging vertices across disconnected mesh components merely because
    // they occupy the same spatial cell: build connected in-cell groups.
    let mut parent: Vec<usize> = (0..nv).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            let k = p[i];
            p[i] = p[k];
            i = p[i];
        }
        i
    }
    let keys: Vec<_> = input
        .vertices
        .iter()
        .map(|&v| key(v, p.cell_size))
        .collect::<Result<_, _>>()?;
    for &(a, b) in edges.keys() {
        let (a, b) = (a as usize, b as usize);
        if locked[a] || locked[b] || keys[a] != keys[b] {
            continue;
        }
        let x = find(&mut parent, a);
        let y = find(&mut parent, b);
        if x != y {
            parent[x.max(y)] = x.min(y);
        }
    }
    let mut groups = BTreeMap::<usize, Cell>::new();
    for (i, v) in input.vertices.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let root = find(&mut parent, i);
        let c = groups.entry(root).or_default();
        c.count += 1;
        for k in 0..3 {
            c.sum[k] += f64::from(v.xyz[k]);
        }
        for k in 0..2 {
            c.uv[k] += f64::from(v.uv[k]);
        }
    }
    if qem {
        for (i, t) in input.triangles.iter().enumerate() {
            if i % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let n = normals[i];
            let a = input.vertices[t[0] as usize].xyz.map(f64::from);
            let plane = [n[0], n[1], n[2], -dot(n, a)];
            for &v in t {
                let root = find(&mut parent, v as usize);
                quad_add(
                    &mut groups.get_mut(&root).ok_or(Error::Invalid)?.quad,
                    plane,
                );
            }
        }
    }
    let mut vertices = Vec::new();
    let mut remap = Vec::with_capacity(nv);
    let mut max_displacement = 0f64;
    for (i, v) in input.vertices.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let g = groups
            .get_mut(&find(&mut parent, i))
            .ok_or(Error::Invalid)?;
        let id = if let Some(id) = g.id {
            id
        } else {
            let n = g.count as f64;
            let center = g.sum.map(|a| a / n);
            let x = if qem && g.count > 1 {
                quad_opt(g.quad, center)
            } else {
                center
            };
            let q = Vertex {
                xyz: x.map(|a| a as f32),
                uv: g.uv.map(|a| (a / n) as f32),
            };
            if !q.xyz.iter().all(|v| v.is_finite()) {
                return Err(Error::Unsafe);
            }
            let id = vertices.len() as u32;
            vertices.push(q);
            g.id = Some(id);
            id
        };
        let q = vertices[id as usize];
        let d = norm(sub(v.xyz.map(f64::from), q.xyz.map(f64::from)));
        let du = (f64::from(v.uv[0]) - f64::from(q.uv[0]))
            .hypot(f64::from(v.uv[1]) - f64::from(q.uv[1]));
        if d > p.max_displacement || du > p.max_uv_delta {
            return Err(Error::Unsafe);
        }
        max_displacement = max_displacement.max(d);
        remap.push(id);
    }
    let mut triangles = Vec::new();
    let mut collapsed = 0usize;
    let mut unique = BTreeSet::new();
    let mut new_edges = BTreeMap::<(u32, u32), (u8, bool)>::new();
    for (i, t) in input.triangles.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let t = t.map(|v| remap[v as usize]);
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            collapsed += 1;
            continue;
        }
        let n = normal(
            vertices[t[0] as usize],
            vertices[t[1] as usize],
            vertices[t[2] as usize],
        )
        .ok_or(Error::Unsafe)?;
        if dot(n, normals[i]) < p.min_normal_cos {
            return Err(Error::Unsafe);
        }
        let mut key = t;
        key.sort_unstable();
        if !unique.insert(key) {
            return Err(Error::Unsafe);
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = new_edges.entry(edge(a, b)).or_insert((0, a < b));
            if e.0 >= 2 || e.0 == 1 && e.1 == (a < b) {
                return Err(Error::Unsafe);
            }
            e.0 += 1;
        }
        triangles.push(t);
    }
    // Reject any change to the original open boundary edge set.
    let before: BTreeSet<_> = edges
        .iter()
        .filter(|(_, e)| e.count == 1)
        .map(|(&(a, b), _)| edge(remap[a as usize], remap[b as usize]))
        .collect();
    let after: BTreeSet<_> = new_edges
        .iter()
        .filter(|(_, e)| e.0 == 1)
        .map(|(&k, _)| k)
        .collect();
    if before != after {
        return Err(Error::Unsafe);
    }
    if triangles.is_empty() {
        return Err(Error::Empty);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(Reduced {
        mesh: Mesh {
            origin: input.origin,
            vertices,
            triangles,
        },
        input_vertices: nv,
        input_triangles: nt,
        max_vertex_displacement: max_displacement,
        collapsed_triangles: collapsed,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Policy {
        Policy {
            cell_size: 2.,
            max_displacement: 1.,
            max_uv_delta: 1.,
            min_normal_cos: 0.5,
            feature_normal_cos: 0.8,
            max_vertices: 100,
            max_triangles: 100,
            max_work_bytes: 1 << 20,
        }
    }
    #[test]
    fn quadric_moves_toward_plane() {
        let mut q = [0.; 10];
        quad_add(&mut q, [0., 0., 1., -2.]);
        let x = quad_opt(q, [1., 3., 5.]);
        assert!((x[2] - 2.).abs() < 1e-6);
        assert!((x[0] - 1.).abs() < 1e-6);
    }
    #[test]
    fn boundary_vertices_are_fixed() {
        let m = Mesh {
            origin: [0.; 3],
            vertices: vec![
                Vertex {
                    xyz: [0., 0., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [1., 0., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [0., 1., 0.],
                    uv: [0.; 2],
                },
            ],
            triangles: vec![[0, 1, 2]],
        };
        let q = reduce(&m, p(), || false).unwrap();
        assert_eq!(q.mesh, m);
        assert_eq!(q.max_vertex_displacement, 0.);
    }
    #[test]
    fn interior_edge_can_collapse_without_opening_boundary() {
        let m = Mesh {
            origin: [0.; 3],
            vertices: vec![
                Vertex {
                    xyz: [-2., -2., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [2., -2., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [2., 2., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [-2., 2., 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [0.1, 0.1, 0.],
                    uv: [0.; 2],
                },
                Vertex {
                    xyz: [0.3, 0.2, 0.],
                    uv: [0.; 2],
                },
            ],
            triangles: vec![
                [0, 1, 4],
                [1, 5, 4],
                [1, 2, 5],
                [2, 3, 5],
                [3, 4, 5],
                [3, 0, 4],
            ],
        };
        let q = reduce_qem(&m, p(), || false).unwrap();
        assert_eq!(q.mesh.vertices.len(), 5);
        assert_eq!(q.mesh.triangles.len(), 4);
        assert!(matches!(
            reduce(
                &m,
                Policy {
                    max_displacement: 0.01,
                    ..p()
                },
                || false
            ),
            Err(Error::Unsafe)
        ));
    }
}
