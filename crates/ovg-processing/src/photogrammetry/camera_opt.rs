//! Joint bundle adjustment for survey georeferencing ("Tối ưu camera").
//! Unknowns: camera poses, 3D points and shared intrinsics groups (Brown model:
//! f, cx, cy, k1-k3, p1-p2). Weighted priors on camera centres and control
//! points fix the datum; no camera is held fixed. Levenberg-Marquardt with the
//! points eliminated by Schur complement and the reduced camera + intrinsics
//! system solved matrix-free by PCG with a block-Jacobi preconditioner.
//! Transactional: inputs change only on success.
use super::bundle::rotation;
use serde::{Deserialize, Serialize};

/// Intrinsic parameters in order f, cx, cy, k1, k2, k3, p1, p2.
pub const K: usize = 8;
type M3 = [[f64; 3]; 3];
type M6 = [[f64; 6]; 6];
type M8 = [[f64; K]; K];

/// Brown-Conrady (OpenCV order) camera, pixels. `aspect` = fy / fx is held fixed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Intrinsics {
    pub f: f64,
    pub aspect: f64,
    pub cx: f64,
    pub cy: f64,
    pub k: [f64; 3],
    pub p: [f64; 2],
}
struct Eval {
    xc: [f64; 3],
    uv: [f64; 2],
    /// d(u, v) / d(camera coordinates)
    duv: [[f64; 3]; 2],
    /// d(u, v) / d(intrinsics)
    dk: [[f64; K]; 2],
}
impl Intrinsics {
    pub fn pinhole(fx: f64, fy: f64, cx: f64, cy: f64) -> Self {
        Self {
            f: fx,
            aspect: fy / fx,
            cx,
            cy,
            k: [0.; 3],
            p: [0.; 2],
        }
    }
    pub fn params(&self) -> [f64; K] {
        [
            self.f, self.cx, self.cy, self.k[0], self.k[1], self.k[2], self.p[0], self.p[1],
        ]
    }
    fn with(&self, d: &[f64]) -> Self {
        let q: [f64; K] = std::array::from_fn(|i| self.params()[i] + d[i]);
        Self {
            f: q[0],
            aspect: self.aspect,
            cx: q[1],
            cy: q[2],
            k: [q[3], q[4], q[5]],
            p: [q[6], q[7]],
        }
    }
    pub fn valid(&self) -> bool {
        self.params().iter().all(|v| v.is_finite())
            && self.f > 0.
            && self.aspect.is_finite()
            && self.aspect > 0.
    }
    fn eval(&self, xc: [f64; 3]) -> Option<Eval> {
        let z = xc[2];
        if !z.is_finite() || z <= 1e-9 {
            return None;
        }
        let (x, y) = (xc[0] / z, xc[1] / z);
        let ([k1, k2, k3], [p1, p2], f, a) = (self.k, self.p, self.f, self.aspect);
        let r2 = x * x + y * y;
        let rad = 1. + r2 * (k1 + r2 * (k2 + r2 * k3));
        let drad = 2. * (k1 + r2 * (2. * k2 + 3. * k3 * r2));
        let xd = x * rad + 2. * p1 * x * y + p2 * (r2 + 2. * x * x);
        let yd = y * rad + p1 * (r2 + 2. * y * y) + 2. * p2 * x * y;
        let d = [
            [
                rad + x * x * drad + 2. * p1 * y + 6. * p2 * x,
                x * y * drad + 2. * p1 * x + 2. * p2 * y,
            ],
            [
                x * y * drad + 2. * p1 * x + 2. * p2 * y,
                rad + y * y * drad + 6. * p1 * y + 2. * p2 * x,
            ],
        ];
        let dn = [[1. / z, 0., -x / z], [0., 1. / z, -y / z]];
        let scale = [f, f * a];
        let duv = std::array::from_fn(|i| {
            std::array::from_fn(|j| scale[i] * (d[i][0] * dn[0][j] + d[i][1] * dn[1][j]))
        });
        let dk = [
            [
                xd,
                1.,
                0.,
                f * x * r2,
                f * x * r2 * r2,
                f * x * r2 * r2 * r2,
                f * 2. * x * y,
                f * (r2 + 2. * x * x),
            ],
            [
                a * yd,
                0.,
                1.,
                f * a * y * r2,
                f * a * y * r2 * r2,
                f * a * y * r2 * r2 * r2,
                f * a * (r2 + 2. * y * y),
                f * a * 2. * x * y,
            ],
        ];
        let uv = [f * xd + self.cx, f * a * yd + self.cy];
        (uv.iter()
            .chain(duv.iter().flatten())
            .chain(dk.iter().flatten()))
        .all(|v| v.is_finite())
        .then_some(Eval { xc, uv, duv, dk })
    }
    /// Pixel of a point in camera coordinates.
    pub fn project(&self, xc: [f64; 3]) -> Option<[f64; 2]> {
        self.eval(xc).map(|e| e.uv)
    }
    /// Normalized undistorted ray direction (x, y, 1) of a pixel.
    pub fn undistort(&self, uv: [f64; 2]) -> Option<[f64; 3]> {
        let xd = (uv[0] - self.cx) / self.f;
        let yd = (uv[1] - self.cy) / (self.f * self.aspect);
        let (mut x, mut y) = (xd, yd);
        for _ in 0..30 {
            let r2 = x * x + y * y;
            let rad = 1. + r2 * (self.k[0] + r2 * (self.k[1] + r2 * self.k[2]));
            let [p1, p2] = self.p;
            x = (xd - 2. * p1 * x * y - p2 * (r2 + 2. * x * x)) / rad;
            y = (yd - p1 * (r2 + 2. * y * y) - 2. * p2 * x * y) / rad;
        }
        let back = self.project([x, y, 1.])?;
        ((back[0] - uv[0]).hypot(back[1] - uv[1]) < 1e-3).then_some([x, y, 1.])
    }
}
/// Weighted position prior. An infinite sigma leaves that axis unconstrained.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Prior {
    pub xyz: [f64; 3],
    pub sigma: [f64; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Pose {
    /// World-to-camera rotation (rows are camera axes).
    pub rotation: M3,
    pub center: [f64; 3],
    pub group: usize,
    pub prior: Option<Prior>,
}
impl Pose {
    pub fn to_camera(&self, x: [f64; 3]) -> [f64; 3] {
        let d: [f64; 3] = std::array::from_fn(|i| x[i] - self.center[i]);
        self.rotation
            .map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2])
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub xyz: [f64; 3],
    pub prior: Option<Prior>,
}
#[derive(Debug, Clone, Copy)]
pub struct Observation {
    pub camera: usize,
    pub point: usize,
    pub pixel: [f64; 2],
    pub sigma_px: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_iterations: u32,
    /// Huber threshold in units of observation sigma.
    pub huber: f64,
    /// Which intrinsics (f, cx, cy, k1, k2, k3, p1, p2) are estimated.
    pub free: [bool; K],
    pub pcg_iterations: u32,
    pub pcg_tolerance: f64,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub initial_cost: f64,
    pub final_cost: f64,
    pub iterations: u32,
    pub accepted: u32,
    pub pcg_iterations: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Unanchored,
    Cancelled,
    NonConverged,
}
fn chol<const N: usize>(a: &[[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let mut l = [[0.; N]; N];
    let scale = (0..N).map(|i| a[i][i].abs()).fold(0., f64::max);
    for i in 0..N {
        for j in 0..=i {
            let s = a[i][j] - (0..j).map(|k| l[i][k] * l[j][k]).sum::<f64>();
            if i == j {
                if !s.is_finite() || s <= scale * 1e-14 || s <= 0. {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    Some(l)
}
fn solve<const N: usize>(l: &[[f64; N]; N], b: [f64; N]) -> [f64; N] {
    let mut y = [0.; N];
    for i in 0..N {
        y[i] = (b[i] - (0..i).map(|j| l[i][j] * y[j]).sum::<f64>()) / l[i][i];
    }
    for i in (0..N).rev() {
        y[i] = (y[i] - (i + 1..N).map(|j| l[j][i] * y[j]).sum::<f64>()) / l[i][i];
    }
    y
}
/// Whitened residual and Jacobians (pose 6: centre then rotation, point 3, intrinsics K).
fn linearize_obs(
    k: &Intrinsics,
    pose: &Pose,
    x: [f64; 3],
    o: &Observation,
) -> Option<([f64; 2], [[f64; 6]; 2], [[f64; 3]; 2], [[f64; K]; 2])> {
    let ev = k.eval(pose.to_camera(x))?;
    let [a, b, c] = ev.xc;
    let rot = [[0., c, -b], [-c, 0., a], [b, -a, 0.]];
    let s = 1. / o.sigma_px;
    let e = [(ev.uv[0] - o.pixel[0]) * s, (ev.uv[1] - o.pixel[1]) * s];
    let jp: [[f64; 3]; 2] = std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            s * (0..3)
                .map(|m| ev.duv[i][m] * pose.rotation[m][j])
                .sum::<f64>()
        })
    });
    let jc = std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            if j < 3 {
                -jp[i][j]
            } else {
                s * (0..3).map(|m| ev.duv[i][m] * rot[m][j - 3]).sum::<f64>()
            }
        })
    });
    let jk = ev.dk.map(|r| r.map(|v| v * s));
    Some((e, jc, jp, jk))
}
fn huber(n: f64, h: f64) -> (f64, f64) {
    if n <= h {
        (0.5 * n * n, 1.)
    } else {
        (h * (n - 0.5 * h), h / n)
    }
}
fn prior_cost(x: [f64; 3], p: Option<Prior>) -> f64 {
    p.map_or(0., |p| {
        (0..3)
            .filter(|&i| p.sigma[i].is_finite())
            .map(|i| 0.5 * ((x[i] - p.xyz[i]) / p.sigma[i]).powi(2))
            .sum()
    })
}
fn cost(g: &[Intrinsics], c: &[Pose], p: &[Point], obs: &[Observation], h: f64) -> Option<f64> {
    let mut v = c.iter().map(|c| prior_cost(c.center, c.prior)).sum::<f64>()
        + p.iter().map(|p| prior_cost(p.xyz, p.prior)).sum::<f64>();
    for o in obs {
        let pose = &c[o.camera];
        let uv = g[pose.group].project(pose.to_camera(p[o.point].xyz))?;
        v += huber(
            (uv[0] - o.pixel[0]).hypot(uv[1] - o.pixel[1]) / o.sigma_px,
            h,
        )
        .0;
    }
    v.is_finite().then_some(v)
}
/// Pixel residual norms, in input order. `None` if a point is behind its camera.
pub fn residuals_px(
    g: &[Intrinsics],
    c: &[Pose],
    p: &[Point],
    obs: &[Observation],
) -> Option<Vec<f64>> {
    obs.iter()
        .map(|o| {
            let pose = &c[o.camera];
            let uv = g
                .get(pose.group)?
                .project(pose.to_camera(p.get(o.point)?.xyz))?;
            Some((uv[0] - o.pixel[0]).hypot(uv[1] - o.pixel[1]))
        })
        .collect()
}
fn add_outer<const R: usize, const C: usize>(
    m: &mut [[f64; C]; R],
    a: &[f64; R],
    b: &[f64; C],
    w: f64,
) {
    for i in 0..R {
        for j in 0..C {
            m[i][j] += w * a[i] * b[j];
        }
    }
}
#[cfg(test)]
fn col<const R: usize>(j: &[[f64; R]; 2], k: usize) -> [f64; 2] {
    [j[0][k], j[1][k]]
}
/// Undamped normal equations with the point blocks kept separate.
struct Lin {
    u: Vec<M6>,
    bc: Vec<[f64; 6]>,
    x: Vec<[[f64; K]; 6]>,
    g: Vec<M8>,
    bg: Vec<[f64; K]>,
    v: Vec<M3>,
    bp: Vec<[f64; 3]>,
    /// Pose-point cross blocks, aligned with `order`.
    w: Vec<[[f64; 3]; 6]>,
    /// Per point, intrinsics-group/point cross blocks.
    y: Vec<Vec<(usize, [[f64; 3]; K])>>,
}
struct Problem<'a> {
    obs: &'a [Observation],
    /// Observation indices grouped by point; `start[p]..start[p+1]`.
    order: Vec<usize>,
    start: Vec<usize>,
    free: [bool; K],
    huber: f64,
}
impl Problem<'_> {
    fn linearize(
        &self,
        groups: &[Intrinsics],
        poses: &[Pose],
        points: &[Point],
        cancelled: &mut impl FnMut() -> bool,
    ) -> Result<Lin, Error> {
        let (n, m) = (poses.len(), groups.len());
        let mut l = Lin {
            u: vec![[[0.; 6]; 6]; n],
            bc: vec![[0.; 6]; n],
            x: vec![[[0.; K]; 6]; n],
            g: vec![[[0.; K]; K]; m],
            bg: vec![[0.; K]; m],
            v: vec![[[0.; 3]; 3]; points.len()],
            bp: vec![[0.; 3]; points.len()],
            w: Vec::with_capacity(self.order.len()),
            y: vec![Vec::new(); points.len()],
        };
        for p in 0..points.len() {
            if p % 1024 == 0 && cancelled() {
                return Err(Error::Cancelled);
            }
            for &oi in &self.order[self.start[p]..self.start[p + 1]] {
                let o = &self.obs[oi];
                let pose = &poses[o.camera];
                let gi = pose.group;
                let (e, jc, jp, mut jk) =
                    linearize_obs(&groups[gi], pose, points[p].xyz, o).ok_or(Error::Invalid)?;
                for (k, free) in self.free.iter().enumerate() {
                    if !free {
                        jk[0][k] = 0.;
                        jk[1][k] = 0.;
                    }
                }
                let w = huber(e[0].hypot(e[1]), self.huber).1;
                let mut cross = [[0.; 3]; 6];
                let mut ycross = [[0.; 3]; K];
                for r in 0..2 {
                    add_outer(&mut l.u[o.camera], &jc[r], &jc[r], w);
                    add_outer(&mut l.x[o.camera], &jc[r], &jk[r], w);
                    add_outer(&mut l.g[gi], &jk[r], &jk[r], w);
                    add_outer(&mut l.v[p], &jp[r], &jp[r], w);
                    add_outer(&mut cross, &jc[r], &jp[r], w);
                    add_outer(&mut ycross, &jk[r], &jp[r], w);
                }
                for i in 0..6 {
                    l.bc[o.camera][i] -= w * (jc[0][i] * e[0] + jc[1][i] * e[1]);
                }
                for i in 0..K {
                    l.bg[gi][i] -= w * (jk[0][i] * e[0] + jk[1][i] * e[1]);
                }
                for i in 0..3 {
                    l.bp[p][i] -= w * (jp[0][i] * e[0] + jp[1][i] * e[1]);
                }
                l.w.push(cross);
                match l.y[p].iter_mut().find(|(g, _)| *g == gi) {
                    Some((_, y)) => {
                        (0..K).for_each(|i| (0..3).for_each(|j| y[i][j] += ycross[i][j]))
                    }
                    None => l.y[p].push((gi, ycross)),
                }
            }
            if let Some(pr) = points[p].prior {
                for i in (0..3).filter(|&i| pr.sigma[i].is_finite()) {
                    let s = pr.sigma[i].powi(-2);
                    l.v[p][i][i] += s;
                    l.bp[p][i] -= s * (points[p].xyz[i] - pr.xyz[i]);
                }
            }
        }
        for (c, pose) in poses.iter().enumerate() {
            if let Some(pr) = pose.prior {
                for i in (0..3).filter(|&i| pr.sigma[i].is_finite()) {
                    let s = pr.sigma[i].powi(-2);
                    l.u[c][i][i] += s;
                    l.bc[c][i] -= s * (pose.center[i] - pr.xyz[i]);
                }
            }
        }
        for g in &mut l.g {
            for (k, free) in self.free.iter().enumerate() {
                if !free {
                    g[k][k] = 1.;
                }
            }
        }
        Ok(l)
    }
}
fn damp<const N: usize>(a: &[[f64; N]; N], lambda: f64) -> [[f64; N]; N] {
    let scale = (0..N).map(|i| a[i][i]).fold(0., f64::max).max(1e-12);
    let mut d = *a;
    for i in 0..N {
        d[i][i] += lambda * a[i][i].max(scale * 1e-9);
    }
    d
}
/// Damped reduced system S = A - B V^-1 B^T over [poses | intrinsics groups].
struct Reduced<'a> {
    l: &'a Lin,
    p: &'a Problem<'a>,
    cam_group: Vec<usize>,
    u: Vec<M6>,
    g: Vec<M8>,
    v: Vec<M3>,
}
impl Reduced<'_> {
    fn dim(&self) -> usize {
        6 * self.u.len() + K * self.g.len()
    }
    fn gi(&self, g: usize) -> usize {
        6 * self.u.len() + K * g
    }
    /// Sum over a point of W^T x_c + Y^T x_g.
    fn gather(&self, pt: usize, x: &[f64], base: usize) -> [f64; 3] {
        let mut t = [0.; 3];
        for (k, &oi) in self.p.order[self.p.start[pt]..self.p.start[pt + 1]]
            .iter()
            .enumerate()
        {
            let w = &self.l.w[base + k];
            let c = 6 * self.p.obs[oi].camera;
            for j in 0..3 {
                t[j] += (0..6).map(|i| w[i][j] * x[c + i]).sum::<f64>();
            }
        }
        for (g, y) in &self.l.y[pt] {
            let o = self.gi(*g);
            for j in 0..3 {
                t[j] += (0..K).map(|i| y[i][j] * x[o + i]).sum::<f64>();
            }
        }
        t
    }
    fn scatter(&self, pt: usize, z: [f64; 3], out: &mut [f64], base: usize) {
        for (k, &oi) in self.p.order[self.p.start[pt]..self.p.start[pt + 1]]
            .iter()
            .enumerate()
        {
            let w = &self.l.w[base + k];
            let c = 6 * self.p.obs[oi].camera;
            for i in 0..6 {
                out[c + i] -= (0..3).map(|j| w[i][j] * z[j]).sum::<f64>();
            }
        }
        for (g, y) in &self.l.y[pt] {
            let o = self.gi(*g);
            for i in 0..K {
                out[o + i] -= (0..3).map(|j| y[i][j] * z[j]).sum::<f64>();
            }
        }
    }
    fn apply(
        &self,
        x: &[f64],
        out: &mut [f64],
        cancelled: &mut impl FnMut() -> bool,
    ) -> Result<(), Error> {
        out.iter_mut().for_each(|v| *v = 0.);
        for (c, u) in self.u.iter().enumerate() {
            let o = self.gi(self.cam_group[c]);
            for i in 0..6 {
                out[6 * c + i] += (0..6).map(|j| u[i][j] * x[6 * c + j]).sum::<f64>()
                    + (0..K).map(|j| self.l.x[c][i][j] * x[o + j]).sum::<f64>();
            }
            for j in 0..K {
                out[o + j] += (0..6)
                    .map(|i| self.l.x[c][i][j] * x[6 * c + i])
                    .sum::<f64>();
            }
        }
        for (g, a) in self.g.iter().enumerate() {
            let o = self.gi(g);
            for i in 0..K {
                out[o + i] += (0..K).map(|j| a[i][j] * x[o + j]).sum::<f64>();
            }
        }
        for pt in 0..self.v.len() {
            if pt % 4096 == 0 && cancelled() {
                return Err(Error::Cancelled);
            }
            let base = self.p.start[pt];
            let z = solve(&self.v[pt], self.gather(pt, x, base));
            self.scatter(pt, z, out, base);
        }
        Ok(())
    }
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
/// One damped LM step: returns (pose+intrinsics step, point step, PCG iterations).
fn step(
    l: &Lin,
    p: &Problem<'_>,
    poses: &[Pose],
    lambda: f64,
    max_it: u32,
    tol: f64,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<Option<(Vec<f64>, Vec<[f64; 3]>, u32)>, Error> {
    let mut v = Vec::with_capacity(l.v.len());
    for a in &l.v {
        match chol(&damp(a, lambda)) {
            Some(c) => v.push(c),
            None => return Ok(None),
        }
    }
    let r = Reduced {
        l,
        p,
        cam_group: poses.iter().map(|c| c.group).collect(),
        u: l.u.iter().map(|a| damp(a, lambda)).collect(),
        g: l.g.iter().map(|a| damp(a, lambda)).collect(),
        v,
    };
    let n = r.dim();
    // Reduced right-hand side and Schur-diagonal preconditioner blocks.
    let mut rhs = vec![0.; n];
    for (c, b) in l.bc.iter().enumerate() {
        rhs[6 * c..6 * c + 6].copy_from_slice(b);
    }
    for (g, b) in l.bg.iter().enumerate() {
        let o = r.gi(g);
        rhs[o..o + K].copy_from_slice(b);
    }
    let mut pc = r.u.clone();
    let mut pg = r.g.clone();
    for pt in 0..r.v.len() {
        if pt % 4096 == 0 && cancelled() {
            return Err(Error::Cancelled);
        }
        let base = p.start[pt];
        let z = solve(&r.v[pt], l.bp[pt]);
        r.scatter(pt, z, &mut rhs, base);
        for (k, &oi) in p.order[p.start[pt]..p.start[pt + 1]].iter().enumerate() {
            let w = &l.w[base + k];
            let q: [[f64; 3]; 6] = std::array::from_fn(|i| solve(&r.v[pt], w[i]));
            let blk = &mut pc[p.obs[oi].camera];
            for i in 0..6 {
                for j in 0..6 {
                    blk[i][j] -= (0..3).map(|m| w[i][m] * q[j][m]).sum::<f64>();
                }
            }
        }
        for (g, y) in &l.y[pt] {
            let q: [[f64; 3]; K] = std::array::from_fn(|i| solve(&r.v[pt], y[i]));
            for i in 0..K {
                for j in 0..K {
                    pg[*g][i][j] -= (0..3).map(|m| y[i][m] * q[j][m]).sum::<f64>();
                }
            }
        }
    }
    let pc: Vec<M6> = pc
        .iter()
        .zip(&r.u)
        .map(|(a, u)| chol(a).or_else(|| chol(u)))
        .collect::<Option<_>>()
        .ok_or(Error::NonConverged)?;
    let pg: Vec<M8> = pg
        .iter()
        .zip(&r.g)
        .map(|(a, g)| chol(a).or_else(|| chol(g)))
        .collect::<Option<_>>()
        .ok_or(Error::NonConverged)?;
    let precondition = |res: &[f64], z: &mut [f64]| {
        for (c, l) in pc.iter().enumerate() {
            let b: [f64; 6] = std::array::from_fn(|i| res[6 * c + i]);
            z[6 * c..6 * c + 6].copy_from_slice(&solve(l, b));
        }
        for (g, l) in pg.iter().enumerate() {
            let o = r.gi(g);
            let b: [f64; K] = std::array::from_fn(|i| res[o + i]);
            z[o..o + K].copy_from_slice(&solve(l, b));
        }
    };
    // Truncated PCG; LM acceptance guards an inexact step.
    let mut x = vec![0.; n];
    let mut res = rhs.clone();
    let mut z = vec![0.; n];
    let mut ap = vec![0.; n];
    let base = dot(&rhs, &rhs).sqrt();
    let mut its = 0;
    if base > 0. {
        precondition(&res, &mut z);
        let mut d = z.clone();
        let mut rz = dot(&res, &z);
        while its < max_it {
            r.apply(&d, &mut ap, cancelled)?;
            let den = dot(&d, &ap);
            if !den.is_finite() || den <= 0. || !rz.is_finite() || rz <= 0. {
                break;
            }
            let alpha = rz / den;
            for i in 0..n {
                x[i] += alpha * d[i];
                res[i] -= alpha * ap[i];
            }
            its += 1;
            if dot(&res, &res).sqrt() <= tol * base {
                break;
            }
            precondition(&res, &mut z);
            let next = dot(&res, &z);
            let beta = next / rz;
            for i in 0..n {
                d[i] = z[i] + beta * d[i];
            }
            rz = next;
        }
    }
    if !x.iter().all(|v| v.is_finite()) {
        return Ok(None);
    }
    let dp = (0..r.v.len())
        .map(|pt| {
            let t = r.gather(pt, &x, p.start[pt]);
            solve(&r.v[pt], std::array::from_fn(|i| l.bp[pt][i] - t[i]))
        })
        .collect();
    Ok(Some((x, dp, its)))
}
/// Need three or more non-collinear fully weighted anchors (priors) overall.
fn anchored(poses: &[Pose], points: &[Point]) -> bool {
    let full = |p: &Option<Prior>| {
        p.filter(|p| p.sigma.iter().all(|s| s.is_finite()))
            .map(|p| p.xyz)
    };
    let a: Vec<[f64; 3]> = poses
        .iter()
        .filter_map(|c| full(&c.prior))
        .chain(points.iter().filter_map(|p| full(&p.prior)))
        .collect();
    let d = |x: [f64; 3], y: [f64; 3]| (0..3).map(|i| (x[i] - y[i]).powi(2)).sum::<f64>().sqrt();
    let Some(&o) = a.first() else { return false };
    let Some(&b) = a.iter().max_by(|x, y| d(o, **x).total_cmp(&d(o, **y))) else {
        return false;
    };
    let len = d(o, b);
    if len <= 1e-6 {
        return false;
    }
    let u: [f64; 3] = std::array::from_fn(|i| (b[i] - o[i]) / len);
    a.iter().any(|x| {
        let v: [f64; 3] = std::array::from_fn(|i| x[i] - o[i]);
        let t = (0..3).map(|i| v[i] * u[i]).sum::<f64>();
        (0..3)
            .map(|i| (v[i] - t * u[i]).powi(2))
            .sum::<f64>()
            .sqrt()
            > 1e-3 * len
    })
}
pub fn optimize(
    groups: &mut [Intrinsics],
    poses: &mut [Pose],
    points: &mut [Point],
    obs: &[Observation],
    policy: Policy,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Report, Error> {
    if groups.len() > 256
        || poses.len() > 10_000
        || points.len() > 2_000_000
        || obs.len() > 20_000_000
        || policy.max_iterations > 200
        || policy.pcg_iterations > 5000
    {
        return Err(Error::Limit);
    }
    let estimate = (obs.len() as u64) * 200
        + (points.len() as u64) * 520
        + (poses.len() as u64) * 1600
        + (groups.len() as u64) * 4096;
    if estimate > policy.max_work_bytes {
        return Err(Error::Limit);
    }
    let finite_prior = |p: &Option<Prior>| {
        p.is_none_or(|p| {
            p.xyz.iter().all(|v| v.is_finite()) && p.sigma.iter().all(|s| !s.is_nan() && *s >= 1e-6)
        })
    };
    if groups.is_empty()
        || poses.len() < 2
        || points.is_empty()
        || policy.max_iterations == 0
        || policy.pcg_iterations == 0
        || !(policy.huber.is_finite() && policy.huber > 0.)
        || !(policy.pcg_tolerance > 0. && policy.pcg_tolerance < 1.)
        || !groups.iter().all(Intrinsics::valid)
        || !poses.iter().all(|c| {
            c.group < groups.len()
                && c.center
                    .iter()
                    .chain(c.rotation.iter().flatten())
                    .all(|v| v.is_finite())
                && finite_prior(&c.prior)
        })
        || !points
            .iter()
            .all(|p| p.xyz.iter().all(|v| v.is_finite()) && finite_prior(&p.prior))
    {
        return Err(Error::Invalid);
    }
    let (mut per_cam, mut per_pt) = (vec![0usize; poses.len()], vec![0usize; points.len()]);
    let mut seen = std::collections::BTreeSet::new();
    for o in obs {
        if o.camera >= poses.len()
            || o.point >= points.len()
            || !o.pixel.iter().all(|v| v.is_finite())
            || !(o.sigma_px.is_finite() && o.sigma_px >= 1e-3)
            || !seen.insert((o.camera, o.point))
        {
            return Err(Error::Invalid);
        }
        per_cam[o.camera] += 1;
        per_pt[o.point] += 1;
    }
    drop(seen);
    if per_cam.iter().any(|&n| n < 6)
        || per_pt
            .iter()
            .zip(points.iter())
            .any(|(&n, p)| n < if p.prior.is_some() { 1 } else { 2 })
        || !anchored(poses, points)
    {
        return Err(Error::Unanchored);
    }
    let mut start = vec![0usize; points.len() + 1];
    for (i, n) in per_pt.iter().enumerate() {
        start[i + 1] = start[i] + n;
    }
    let mut fill = start.clone();
    let mut order = vec![0usize; obs.len()];
    for (i, o) in obs.iter().enumerate() {
        order[fill[o.point]] = i;
        fill[o.point] += 1;
    }
    let problem = Problem {
        obs,
        order,
        start,
        free: policy.free,
        huber: policy.huber,
    };
    let (mut g, mut c, mut x) = (groups.to_vec(), poses.to_vec(), points.to_vec());
    let initial = cost(&g, &c, &x, obs, policy.huber).ok_or(Error::Invalid)?;
    let (mut current, mut lambda) = (initial, 1e-4);
    let mut report = Report {
        initial_cost: initial,
        final_cost: initial,
        iterations: 0,
        accepted: 0,
        pcg_iterations: 0,
    };
    'outer: for _ in 0..policy.max_iterations {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        report.iterations += 1;
        let l = problem.linearize(&g, &c, &x, &mut cancelled)?;
        loop {
            if lambda > 1e10 {
                break 'outer;
            }
            let Some((d, dp, its)) = step(
                &l,
                &problem,
                &c,
                lambda,
                policy.pcg_iterations,
                policy.pcg_tolerance,
                &mut cancelled,
            )?
            else {
                lambda *= 10.;
                continue;
            };
            report.pcg_iterations += u64::from(its);
            let n6 = 6 * c.len();
            let next_g: Vec<_> = g
                .iter()
                .enumerate()
                .map(|(i, k)| k.with(&d[n6 + K * i..n6 + K * i + K]))
                .collect();
            let next_c: Vec<Pose> = c
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let s = &d[6 * i..6 * i + 6];
                    let r = rotation([s[3], s[4], s[5]]);
                    Pose {
                        center: std::array::from_fn(|k| p.center[k] + s[k]),
                        rotation: std::array::from_fn(|a| {
                            std::array::from_fn(|b| {
                                (0..3).map(|m| r[a][m] * p.rotation[m][b]).sum()
                            })
                        }),
                        ..*p
                    }
                })
                .collect();
            let next_x: Vec<Point> = x
                .iter()
                .zip(&dp)
                .map(|(p, d)| Point {
                    xyz: std::array::from_fn(|k| p.xyz[k] + d[k]),
                    ..*p
                })
                .collect();
            let candidate = if next_g.iter().all(Intrinsics::valid) {
                cost(&next_g, &next_c, &next_x, obs, policy.huber)
            } else {
                None
            };
            match candidate {
                Some(v) if v < current => {
                    let gain = current - v;
                    (g, c, x, current) = (next_g, next_c, next_x, v);
                    report.accepted += 1;
                    lambda = (lambda / 3.).max(1e-12);
                    if gain <= 1e-10 * current.max(1.) {
                        break 'outer;
                    }
                    break;
                }
                _ => lambda *= 10.,
            }
        }
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    if report.accepted == 0 && initial > 1e-12 {
        return Err(Error::NonConverged);
    }
    report.final_cost = current;
    groups.copy_from_slice(&g);
    poses.copy_from_slice(&c);
    points.copy_from_slice(&x);
    Ok(report)
}
/// Point from fixed cameras by Gauss-Newton on the full projection model.
/// Returns the point and its pixel RMSE; `None` without two diverging rays.
pub fn triangulate(
    groups: &[Intrinsics],
    poses: &[Pose],
    marks: &[(usize, [f64; 2])],
) -> Option<([f64; 3], f64)> {
    if marks.len() < 2 {
        return None;
    }
    // Least-squares ray intersection as the starting point.
    let (mut a, mut b) = ([[0.; 3]; 3], [0.; 3]);
    let mut dirs = Vec::new();
    for &(ci, uv) in marks {
        let c = poses.get(ci)?;
        let r = groups.get(c.group)?.undistort(uv)?;
        let w: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| c.rotation[j][i] * r[j]).sum());
        let n = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
        let d = w.map(|v| v / n);
        for i in 0..3 {
            for j in 0..3 {
                let m = if i == j { 1. } else { 0. } - d[i] * d[j];
                a[i][j] += m;
                b[i] += m * c.center[j];
            }
        }
        dirs.push(d);
    }
    let diverge = dirs.iter().enumerate().any(|(i, u)| {
        dirs[i + 1..]
            .iter()
            .any(|v| (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).abs() < 0.9999)
    });
    if !diverge {
        return None;
    }
    let mut x = solve(&chol(&a)?, b);
    for _ in 0..20 {
        let (mut h, mut g) = ([[0.; 3]; 3], [0.; 3]);
        for &(ci, uv) in marks {
            let o = Observation {
                camera: ci,
                point: 0,
                pixel: uv,
                sigma_px: 1.,
            };
            let (e, _, jp, _) = linearize_obs(&groups[poses[ci].group], &poses[ci], x, &o)?;
            for r in 0..2 {
                add_outer(&mut h, &jp[r], &jp[r], 1.);
                for i in 0..3 {
                    g[i] -= jp[r][i] * e[r];
                }
            }
        }
        let d = solve(&chol(&h)?, g);
        x = std::array::from_fn(|i| x[i] + d[i]);
        if d.iter().map(|v| v * v).sum::<f64>().sqrt() < 1e-9 {
            break;
        }
    }
    let mut sum = 0.;
    for &(ci, uv) in marks {
        let p = groups[poses[ci].group].project(poses[ci].to_camera(x))?;
        sum += (p[0] - uv[0]).powi(2) + (p[1] - uv[1]).powi(2);
    }
    Some((x, (sum / marks.len() as f64).sqrt()))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    /// Deterministic xorshift + Box-Muller for seeded synthetic noise.
    pub(crate) struct Rng(u64);
    impl Rng {
        pub(crate) fn new(seed: u64) -> Self {
            Self(seed.max(1))
        }
        pub(crate) fn uniform(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        pub(crate) fn normal(&mut self) -> f64 {
            let (a, b) = (self.uniform().max(1e-300), self.uniform());
            (-2. * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
        }
    }
    pub(crate) fn truth_intrinsics() -> Intrinsics {
        Intrinsics {
            f: 3000.,
            aspect: 1.,
            cx: 2004.,
            cy: 1497.,
            k: [-0.06, 0.012, 0.],
            p: [3e-4, -2e-4],
        }
    }
    /// 48 cameras at 100 m over 260 x 220 m terrain with relief.
    pub(crate) fn block(rng: &mut Rng) -> (Vec<Pose>, Vec<[f64; 3]>) {
        let mut poses = Vec::new();
        // 80 % forward, 70 % side overlap (survey practice) plus two 20-degree oblique strips.
        for (row, y) in [-75., -45., -15., 15., 45., 75.].into_iter().enumerate() {
            for x in (0..8).map(|i| -87.5 + 25. * f64::from(i)) {
                let tilt = if row == 2 {
                    0.35
                } else if row == 3 {
                    -0.35
                } else {
                    0.
                };
                // Camera looking down (+z camera = -up), small tilt about the east axis.
                let down = [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]];
                let r = rotation([
                    tilt + 0.01 * rng.normal(),
                    0.01 * rng.normal(),
                    0.02 * rng.normal(),
                ]);
                let rot = std::array::from_fn(|i| {
                    std::array::from_fn(|j| (0..3).map(|m| r[i][m] * down[m][j]).sum())
                });
                poses.push(Pose {
                    rotation: rot,
                    center: [x, y + tilt * 100., 100. + rng.normal()],
                    group: 0,
                    prior: None,
                });
            }
        }
        let points = (0..600)
            .map(|_| {
                let (x, y) = (rng.uniform() * 260. - 130., rng.uniform() * 220. - 110.);
                [
                    x,
                    y,
                    8. * (x / 50.).sin() * (y / 70.).cos() + 3. * rng.normal(),
                ]
            })
            .collect();
        (poses, points)
    }
    /// Noisy in-frame observations; points seen fewer than `min_views` times are dropped.
    pub(crate) fn observe(
        k: &Intrinsics,
        poses: &[Pose],
        pts: &[[f64; 3]],
        noise: f64,
        min_views: usize,
        rng: &mut Rng,
    ) -> (Vec<[f64; 3]>, Vec<Observation>) {
        let (mut kept, mut obs) = (Vec::new(), Vec::new());
        for x in pts {
            let seen: Vec<_> = poses
                .iter()
                .enumerate()
                .filter_map(|(ci, c)| {
                    k.project(c.to_camera(*x))
                        .filter(|uv| (0. ..4000.).contains(&uv[0]) && (0. ..3000.).contains(&uv[1]))
                        .map(|uv| (ci, uv))
                })
                .collect();
            if seen.len() < min_views {
                continue;
            }
            for (ci, uv) in seen {
                obs.push(Observation {
                    camera: ci,
                    point: kept.len(),
                    pixel: [uv[0] + noise * rng.normal(), uv[1] + noise * rng.normal()],
                    sigma_px: noise.max(0.5),
                });
            }
            kept.push(*x);
        }
        (kept, obs)
    }
    #[test]
    fn jacobians_match_finite_differences() {
        let k = truth_intrinsics();
        let mut rng = Rng::new(7);
        let (poses, pts) = block(&mut rng);
        let pose = poses[6];
        let x = pts
            .iter()
            .copied()
            .find(|p| {
                k.project(pose.to_camera(*p)).is_some_and(|uv| {
                    uv[0] > 500. && uv[1] > 500. && uv[0] < 3500. && uv[1] < 2500.
                })
            })
            .unwrap();
        let o = Observation {
            camera: 0,
            point: 0,
            pixel: [0., 0.],
            sigma_px: 1.,
        };
        let (e0, jc, jp, jk) = linearize_obs(&k, &pose, x, &o).unwrap();
        let check = |num: [f64; 2], ana: [f64; 2]| {
            for r in 0..2 {
                assert!(
                    (num[r] - ana[r]).abs() <= 1e-6 * ana[r].abs().max(1.),
                    "{num:?} vs {ana:?}"
                );
            }
        };
        // Central differences: SC-001 needs 1e-6 relative agreement.
        let num = |f: &dyn Fn(f64) -> [f64; 2], s: f64| {
            let (a, b) = (f(s), f(-s));
            [(a[0] - b[0]) / (2. * s), (a[1] - b[1]) / (2. * s)]
        };
        let turn = |i: usize, s: f64| {
            let mut w = [0.; 3];
            w[i] = s;
            let r = rotation(w);
            Pose {
                rotation: std::array::from_fn(|a| {
                    std::array::from_fn(|b| (0..3).map(|m| r[a][m] * pose.rotation[m][b]).sum())
                }),
                ..pose
            }
        };
        for i in 0..3 {
            check(
                num(
                    &|s| {
                        let mut y = x;
                        y[i] += s;
                        linearize_obs(&k, &pose, y, &o).unwrap().0
                    },
                    1e-4,
                ),
                col(&jp, i),
            );
            check(
                num(
                    &|s| {
                        let mut p = pose;
                        p.center[i] += s;
                        linearize_obs(&k, &p, x, &o).unwrap().0
                    },
                    1e-4,
                ),
                col(&jc, i),
            );
            check(
                num(&|s| linearize_obs(&k, &turn(i, s), x, &o).unwrap().0, 1e-7),
                col(&jc, i + 3),
            );
        }
        for i in 0..K {
            let s = if i < 3 { 1e-3 } else { 1e-6 };
            check(
                num(
                    &|s| {
                        let mut d = [0.; K];
                        d[i] = s;
                        linearize_obs(&k.with(&d), &pose, x, &o).unwrap().0
                    },
                    s,
                ),
                col(&jk, i),
            );
        }
        let uv = k.project([0.31, -0.22, 1.]).unwrap();
        let r = k.undistort(uv).unwrap();
        assert!((r[0] - 0.31).abs() < 1e-9 && (r[1] + 0.22).abs() < 1e-9);
    }
    /// Synthetic survey: tie points, GCPs (first `controls` are control), surveyed
    /// GCP coordinates with `survey_sigma` noise, perturbed start.
    pub(crate) struct Survey {
        pub(crate) truth_poses: Vec<Pose>,
        pub(crate) truth_points: Vec<[f64; 3]>,
        pub(crate) poses: Vec<Pose>,
        pub(crate) points: Vec<Point>,
        pub(crate) obs: Vec<Observation>,
        pub(crate) gcp_truth: Vec<[f64; 3]>,
        pub(crate) gcp_surveyed: Vec<[f64; 3]>,
        pub(crate) gcp_marks: Vec<Vec<(usize, [f64; 2])>>,
    }
    pub(crate) fn survey(seed: u64, gcps: usize, survey_sigma: f64) -> Survey {
        let k = truth_intrinsics();
        let mut rng = Rng::new(seed);
        let (truth_poses, pts) = block(&mut rng);
        let (pts, obs) = observe(&k, &truth_poses, &pts, 0.5, 2, &mut rng);
        let mut gcp_truth = Vec::new();
        let mut gcp_marks = Vec::new();
        while gcp_truth.len() < gcps {
            let i = gcp_truth.len();
            // Spread on a ring plus centre so controls surround the block.
            let a = i as f64 * 2.4;
            let r = if i == 0 {
                0.
            } else {
                35. + 55. * ((i % 3) as f64 / 2.)
            };
            let (x, y) = (
                r * a.cos() + 3. * rng.normal(),
                0.8 * r * a.sin() + 3. * rng.normal(),
            );
            let p = [x, y, 8. * (x / 50.).sin() * (y / 70.).cos()];
            let (_, o) = observe(&k, &truth_poses, &[p], 0.5, 3, &mut rng);
            if o.is_empty() {
                continue;
            }
            gcp_marks.push(o.iter().map(|o| (o.camera, o.pixel)).collect());
            gcp_truth.push(p);
        }
        let gcp_surveyed = gcp_truth
            .iter()
            .map(|p| p.map(|v| v + survey_sigma * rng.normal()))
            .collect();
        let poses = truth_poses
            .iter()
            .map(|c| {
                let r = rotation([
                    0.01 * rng.normal(),
                    0.01 * rng.normal(),
                    0.01 * rng.normal(),
                ]);
                Pose {
                    rotation: std::array::from_fn(|a| {
                        std::array::from_fn(|b| (0..3).map(|m| r[a][m] * c.rotation[m][b]).sum())
                    }),
                    center: c.center.map(|v| v + rng.normal()),
                    ..*c
                }
            })
            .collect();
        let points = pts
            .iter()
            .map(|p| Point {
                xyz: p.map(|v| v + 0.5 * rng.normal()),
                prior: None,
            })
            .collect::<Vec<_>>();
        Survey {
            truth_poses,
            truth_points: pts,
            poses,
            points,
            obs,
            gcp_truth,
            gcp_surveyed,
            gcp_marks,
        }
    }
    fn rmse(v: &[[f64; 3]]) -> [f64; 3] {
        std::array::from_fn(|i| {
            (v.iter().map(|d| d[i] * d[i]).sum::<f64>() / v.len() as f64).sqrt()
        })
    }
    fn policy(free: [bool; K]) -> Policy {
        Policy {
            max_iterations: 60,
            huber: 3.,
            free,
            pcg_iterations: 300,
            pcg_tolerance: 1e-8,
            max_work_bytes: 1 << 30,
        }
    }
    /// Control GCPs join the adjustment as weighted points with marks; checks are
    /// triangulated afterwards with the optimized cameras.
    fn solve_survey(
        s: &mut Survey,
        controls: usize,
        camera_sigma: Option<f64>,
        free: [bool; K],
        start: Intrinsics,
    ) -> (Intrinsics, [f64; 3], [f64; 3]) {
        let mut rng = Rng::new(99);
        if let Some(sigma) = camera_sigma {
            for (c, t) in s.poses.iter_mut().zip(&s.truth_poses) {
                c.prior = Some(Prior {
                    xyz: t.center.map(|v| v + sigma * rng.normal()),
                    sigma: [sigma; 3],
                });
            }
        }
        let mut obs = s.obs.clone();
        let mut points = s.points.clone();
        for i in 0..controls {
            for &(camera, pixel) in &s.gcp_marks[i] {
                obs.push(Observation {
                    camera,
                    point: points.len(),
                    pixel,
                    sigma_px: 0.5,
                });
            }
            points.push(Point {
                xyz: s.gcp_surveyed[i],
                prior: Some(Prior {
                    xyz: s.gcp_surveyed[i],
                    sigma: [0.02; 3],
                }),
            });
        }
        let mut g = [start];
        let r = optimize(
            &mut g,
            &mut s.poses,
            &mut points,
            &obs,
            policy(free),
            || false,
        )
        .unwrap();
        assert!(r.final_cost < r.initial_cost && r.accepted > 0);
        let (mut surveyed, mut truth) = (Vec::new(), Vec::new());
        for i in controls..s.gcp_truth.len() {
            let (x, _) = triangulate(&g, &s.poses, &s.gcp_marks[i]).unwrap();
            surveyed.push(std::array::from_fn(|k| x[k] - s.gcp_surveyed[i][k]));
            truth.push(std::array::from_fn(|k| x[k] - s.gcp_truth[i][k]));
        }
        let n = s.points.len();
        s.points.copy_from_slice(&points[..n]);
        (g[0], rmse(&surveyed), rmse(&truth))
    }
    #[test]
    fn control_gcps_recover_intrinsics_and_check_accuracy() {
        let mut s = survey(11, 17, 0.02);
        let start = Intrinsics {
            f: 3090.,
            cx: 2014.,
            cy: 1487.,
            k: [0.; 3],
            p: [0.; 2],
            ..truth_intrinsics()
        };
        let (k, vs_survey, vs_truth) = solve_survey(&mut s, 5, None, [true; K], start);
        eprintln!("SC-002 f={:.2} k={:?} p={:?} check RMSE vs surveyed {vs_survey:?} vs truth {vs_truth:?}", k.f, k.k, k.p);
        assert!((k.f - 3000.).abs() / 3000. < 0.002, "f {}", k.f);
        // GSD is 3.3 cm. Truth: photogrammetric error; surveyed adds 2 cm per axis.
        assert!(
            vs_truth[0].hypot(vs_truth[1]) <= 0.03 && vs_truth[2] <= 0.03,
            "{vs_truth:?}"
        );
        assert!(
            vs_survey[0].hypot(vs_survey[1]) <= 0.045 && vs_survey[2] <= 0.04,
            "{vs_survey:?}"
        );
        let res = residuals_px(&[k], &s.poses, &s.points, &s.obs).unwrap();

        let rms = (res.iter().map(|v| v * v).sum::<f64>() / res.len() as f64).sqrt();
        // Isotropic 0.5 px per axis noise gives about 0.71 px per observation.
        assert!(rms < 0.8, "reprojection {rms}");
    }
    #[test]
    fn rtk_camera_priors_without_control() {
        let mut s = survey(23, 12, 0.02);
        let start = Intrinsics {
            f: 3040.,
            k: [0.; 3],
            p: [0.; 2],
            ..truth_intrinsics()
        };
        let free = [true, true, true, true, true, false, true, true];
        let (k, vs_survey, vs_truth) = solve_survey(&mut s, 0, Some(0.03), free, start);
        eprintln!(
            "SC-003 f={:.2} check RMSE vs surveyed {vs_survey:?} vs truth {vs_truth:?}",
            k.f
        );
        assert!(
            vs_truth[0].hypot(vs_truth[1]) <= 0.04 && vs_truth[2] <= 0.05,
            "{vs_truth:?}"
        );
        assert!(
            vs_survey[0].hypot(vs_survey[1]) <= 0.06 && vs_survey[2] <= 0.06,
            "{vs_survey:?}"
        );
    }
    #[test]
    fn rejects_unanchored_and_cancel_is_transactional() {
        let k = truth_intrinsics();
        let mut rng = Rng::new(3);
        let (mut poses, pts) = block(&mut rng);
        let (pts, obs) = observe(&k, &poses, &pts, 0.5, 2, &mut rng);
        let mut points: Vec<Point> = pts.iter().map(|&xyz| Point { xyz, prior: None }).collect();
        let policy = Policy {
            max_iterations: 5,
            huber: 3.,
            free: [false; K],
            pcg_iterations: 50,
            pcg_tolerance: 1e-6,
            max_work_bytes: 1 << 30,
        };
        let mut g = [k];
        assert_eq!(
            optimize(&mut g, &mut poses, &mut points, &obs, policy, || false).unwrap_err(),
            Error::Unanchored
        );
        // Collinear camera priors leave roll about the strip free.
        for c in poses.iter_mut().take(5) {
            c.prior = Some(Prior {
                xyz: [c.center[0], c.center[1], 100.],
                sigma: [0.03; 3],
            });
        }
        assert_eq!(
            optimize(&mut g, &mut poses, &mut points, &obs, policy, || false).unwrap_err(),
            Error::Unanchored
        );
        for c in poses.iter_mut() {
            c.prior = Some(Prior {
                xyz: c.center,
                sigma: [0.03; 3],
            });
        }
        let before = points[0].xyz;
        assert_eq!(
            optimize(&mut g, &mut poses, &mut points, &obs, policy, || true).unwrap_err(),
            Error::Cancelled
        );
        assert_eq!(points[0].xyz, before);
    }
}
