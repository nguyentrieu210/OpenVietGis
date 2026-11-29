//! Bounded local PCA normals for oriented Poisson input. A trusted acquisition
//! viewpoint is required for sign orientation; multi-view visibility and
//! globally consistent orientation of closed surfaces are not inferred.
use super::fused_ply;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Degenerate,
    Cloud(fused_ply::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub radius: f64,
    pub min_neighbors: usize,
    pub max_neighbors: usize,
    pub max_candidates: usize,
    pub max_points: usize,
    pub max_work_bytes: u64,
    pub max_checks: u64,
    pub max_curvature: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub xyz: [f64; 3],
    pub rgb: [u8; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Oriented {
    pub point: Point,
    pub normal: [f64; 3],
    pub curvature: f64,
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cell(x: [f64; 3], r: f64) -> Result<[i64; 3], Error> {
    let mut k = [0; 3];
    for i in 0..3 {
        let q = (x[i] / r).floor();
        if !q.is_finite() || q.abs() > 1e12 {
            return Err(Error::Invalid);
        }
        k[i] = q as i64;
    }
    Ok(k)
}
fn valid(p: Policy) -> bool {
    p.radius.is_finite()
        && p.radius >= 1e-9
        && p.radius <= 1e7
        && p.min_neighbors >= 3
        && p.min_neighbors <= p.max_neighbors
        && p.max_neighbors <= 256
        && p.max_candidates >= p.max_neighbors
        && p.max_candidates <= 65536
        && p.max_points >= 4
        && p.max_points <= 5_000_000
        && p.max_checks > 0
        && p.max_curvature.is_finite()
        && (0. ..=1. / 3.).contains(&p.max_curvature)
}
/// Symmetric 3x3 Jacobi eigensolver; eigenvectors are columns.
fn eigen(mut a: [[f64; 3]; 3]) -> Option<([f64; 3], [[f64; 3]; 3])> {
    let mut v = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..32 {
        let (mut p, mut q) = (0, 1);
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > a[p][q].abs() {
                p = i;
                q = j;
            }
        }
        let scale = a[0][0].abs() + a[1][1].abs() + a[2][2].abs();
        if a[p][q].abs() <= scale * 1e-14 {
            break;
        }
        let theta = 0.5 * (2. * a[p][q]).atan2(a[q][q] - a[p][p]);
        let (s, c) = theta.sin_cos();
        let (ap, aq, apq) = (a[p][p], a[q][q], a[p][q]);
        for k in 0..3 {
            if k != p && k != q {
                let (x, y) = (a[k][p], a[k][q]);
                a[k][p] = c * x - s * y;
                a[p][k] = a[k][p];
                a[k][q] = s * x + c * y;
                a[q][k] = a[k][q];
            }
        }
        a[p][p] = c * c * ap - 2. * s * c * apq + s * s * aq;
        a[q][q] = s * s * ap + 2. * s * c * apq + c * c * aq;
        a[p][q] = 0.;
        a[q][p] = 0.;
        for row in &mut v {
            let (x, y) = (row[p], row[q]);
            row[p] = c * x - s * y;
            row[q] = s * x + c * y;
        }
    }
    let e = [a[0][0], a[1][1], a[2][2]];
    if e.iter().any(|x| !x.is_finite()) || v.iter().flatten().any(|x| !x.is_finite()) {
        None
    } else {
        Some((e, v))
    }
}
/// Rejects poorly supported/line-like neighborhoods instead of inventing normals.
/// All retained points are oriented toward the supplied acquisition viewpoint.
pub fn estimate(
    points: &[Point],
    viewpoint: [f64; 3],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Vec<Oriented>, Error> {
    if !valid(p) || !viewpoint.iter().all(|v| v.is_finite()) || points.len() < 4 {
        return Err(Error::Invalid);
    }
    if points.len() > p.max_points
        || points.len() as u64 * 320 + p.max_candidates as u64 * 24 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut grid = BTreeMap::<[i64; 3], Vec<usize>>::new();
    for (i, x) in points.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        grid.entry(cell(x.xyz, p.radius)?).or_default().push(i);
    }
    let mut out = Vec::with_capacity(points.len());
    let mut checks = 0u64;
    let r2 = p.radius * p.radius;
    for (i, x) in points.iter().enumerate() {
        if stop() {
            return Err(Error::Cancelled);
        }
        let k = cell(x.xyz, p.radius)?;
        let mut candidates = Vec::new();
        let mut visited = 0usize;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(ids) = grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) {
                        for &j in ids {
                            checks += 1;
                            visited += 1;
                            if checks > p.max_checks || visited > p.max_candidates {
                                return Err(Error::Limit);
                            }
                            if j == i {
                                continue;
                            }
                            let d = sub(points[j].xyz, x.xyz);
                            let d2 = dot(d, d);
                            if d2 > 0. && d2 <= r2 {
                                candidates.push((d2, j));
                            }
                        }
                    }
                }
            }
        }
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        candidates.truncate(p.max_neighbors);
        if candidates.len() < p.min_neighbors {
            continue;
        }
        let n = candidates.len() as f64 + 1.;
        let mut mean = [0.; 3];
        for &(_, j) in &candidates {
            let d = sub(points[j].xyz, x.xyz);
            for a in 0..3 {
                mean[a] += d[a] / n;
            }
        }
        let mut cov = [[0.; 3]; 3];
        for j in std::iter::once(i).chain(candidates.iter().map(|v| v.1)) {
            let d = sub(sub(points[j].xyz, x.xyz), mean);
            for a in 0..3 {
                for b in 0..3 {
                    cov[a][b] += d[a] * d[b] / n;
                }
            }
        }
        let Some((e, v)) = eigen(cov) else {
            return Err(Error::Invalid);
        };
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| e[a].total_cmp(&e[b]));
        let trace = e.iter().map(|v| v.max(0.)).sum::<f64>();
        if trace <= r2 * 1e-16 || e[order[1]] <= trace * 1e-8 {
            continue;
        }
        let curvature = e[order[0]].max(0.) / trace;
        if curvature > p.max_curvature {
            continue;
        }
        let mut normal: [f64; 3] = std::array::from_fn(|k| v[k][order[0]]);
        let d = sub(viewpoint, x.xyz);
        let sign = dot(normal, d);
        if sign.abs() <= d[0].hypot(d[1]).hypot(d[2]) * 1e-9 {
            continue;
        }
        if sign < 0. {
            normal = normal.map(|v| -v);
        }
        out.push(Oriented {
            point: *x,
            normal,
            curvature,
        });
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    if out.len() < 4 {
        return Err(Error::Degenerate);
    }
    Ok(out)
}
/// Bounded PLY adapter. Output writer must be a private staging file; discard
/// partial data on I/O failure/cancellation. No full-cloud out-of-core claim.
pub fn orient_ply(
    reader: impl Read,
    mut writer: impl Write,
    cloud: fused_ply::Policy,
    viewpoint: [f64; 3],
    p: Policy,
    max_output_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<(u64, u64), Error> {
    if !valid(p)
        || p.max_points as u64 * 320 + p.max_candidates as u64 * 24 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut points = Vec::new();
    let summary = fused_ply::visit_rgb(reader, cloud, &mut stop, |xyz, rgb| {
        if points.len() >= p.max_points {
            return Err(fused_ply::Error::Limit);
        }
        points.push(Point { xyz, rgb });
        Ok(())
    })
    .map_err(Error::Cloud)?;
    let normals = estimate(&points, viewpoint, p, &mut stop)?;
    let header=format!("ply\nformat binary_little_endian 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",normals.len());
    if header.len() as u64 + 27 * normals.len() as u64 > max_output_bytes {
        return Err(Error::Limit);
    }
    writer.write_all(header.as_bytes())?;
    for (i, q) in normals.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        for x in q.point.xyz.into_iter().chain(q.normal) {
            let f = x as f32;
            if !f.is_finite() {
                return Err(Error::Invalid);
            }
            writer.write_all(&f.to_le_bytes())?;
        }
        writer.write_all(&q.point.rgb)?;
    }
    writer.flush()?;
    Ok((summary.count, normals.len() as u64))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Policy {
        Policy {
            radius: 2.,
            min_neighbors: 3,
            max_neighbors: 16,
            max_candidates: 32,
            max_points: 32,
            max_work_bytes: 1 << 20,
            max_checks: 10000,
            max_curvature: 0.01,
        }
    }
    #[test]
    fn tilted_plane_oriented_toward_viewpoint() {
        let mut points = Vec::new();
        for x in -1..=1 {
            for y in -1..=1 {
                points.push(Point {
                    xyz: [x as f64, y as f64, 0.5 * x as f64],
                    rgb: [1, 2, 3],
                });
            }
        }
        let out = estimate(&points, [0., 0., 10.], p(), || false).unwrap();
        for q in out {
            assert!(q.normal[2] > 0.89);
            assert!((q.normal[0] + 0.5 * q.normal[2]).abs() < 1e-8);
        }
    }
    #[test]
    fn collinear_support_rejected() {
        let a: Vec<_> = (0..5)
            .map(|i| Point {
                xyz: [i as f64 * 0.1, 0., 0.],
                rgb: [0; 3],
            })
            .collect();
        assert!(matches!(
            estimate(&a, [0., 0., 1.], p(), || false),
            Err(Error::Degenerate)
        ));
    }
}
