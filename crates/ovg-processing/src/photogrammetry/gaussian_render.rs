//! Bounded reference perspective Gaussian splat renderer, DC color only.
//! First-order projection of anisotropic 3D covariance; global center-depth
//! sort and front-to-back alpha compositing. Not differentiable or GPU accelerated.
use super::{gaussian::Splat, ortho::Camera};
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_splats: usize,
    pub max_pixels: usize,
    pub max_work_bytes: u64,
    pub max_pixel_visits: u64,
    pub near: f64,
    pub far: f64,
    pub max_radius_px: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug)]
pub struct Frame {
    pub rgba: Vec<u8>,
    pub visible: usize,
    pub visits: u64,
}
struct Projected {
    z: f64,
    index: usize,
    uv: [f64; 2],
    inv: [f64; 3],
    radius: f64,
    opacity: f64,
    rgb: [f64; 3],
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn rotation(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [w, x, y, z] = q;
    [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - w * z),
            2. * (x * z + w * y),
        ],
        [
            2. * (x * y + w * z),
            1. - 2. * (x * x + z * z),
            2. * (y * z - w * x),
        ],
        [
            2. * (x * z - w * y),
            2. * (y * z + w * x),
            1. - 2. * (x * x + y * y),
        ],
    ]
}
fn project(c: Camera, s: Splat, index: usize, p: Policy) -> Result<Option<Projected>, Error> {
    if !s
        .center
        .iter()
        .chain(s.scale.iter())
        .chain(s.rotation_wxyz.iter())
        .chain(s.dc.iter())
        .all(|v| v.is_finite())
        || s.scale.iter().any(|v| *v <= 0.)
        || !s.opacity.is_finite()
        || !(0. ..=1.).contains(&s.opacity)
    {
        return Err(Error::Invalid);
    }
    let norm = s.rotation_wxyz.iter().fold(0f64, |a, &b| a.hypot(b));
    if (norm - 1.).abs() > 1e-6 {
        return Err(Error::Invalid);
    }
    let d = std::array::from_fn(|i| s.center[i] - c.center[i]);
    let [x, y, z] = c.world_to_camera.map(|r| dot(r, d));
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return Err(Error::Invalid);
    }
    if z < p.near || z > p.far || s.opacity == 0. {
        return Ok(None);
    }
    let uv = [c.fx * x / z + c.cx, c.fy * y / z + c.cy];
    let j = [
        [c.fx / z, 0., -c.fx * x / (z * z)],
        [0., c.fy / z, -c.fy * y / (z * z)],
    ];
    let r = rotation(s.rotation_wxyz);
    // Matrix A = J * R_camera * R_splat * diag(scale).
    let mut a = [[0.; 3]; 2];
    for k in 0..3 {
        let axis = [r[0][k], r[1][k], r[2][k]];
        let axis = c.world_to_camera.map(|v| dot(v, axis));
        for i in 0..2 {
            a[i][k] = dot(j[i], axis) * s.scale[k];
        }
    }
    let (xx, xy, yy) = (
        dot(a[0], a[0]) + 0.3,
        dot(a[0], a[1]),
        dot(a[1], a[1]) + 0.3,
    );
    let det = xx * yy - xy * xy;
    let radius = 3. * ((xx + yy + (xx - yy).hypot(2. * xy)) / 2.).sqrt();
    if !uv.iter().all(|v| v.is_finite()) || !det.is_finite() || det <= 0. || !radius.is_finite() {
        return Err(Error::Invalid);
    }
    if radius > p.max_radius_px {
        return Err(Error::Limit);
    }
    Ok(Some(Projected {
        z,
        index,
        uv,
        inv: [yy / det, -xy / det, xx / det],
        radius,
        opacity: s.opacity,
        rgb: s.dc.map(|v| (0.5 + 0.28209479177387814 * v).clamp(0., 1.)),
    }))
}
pub fn render(
    camera: Camera,
    splats: &[Splat],
    width: u32,
    height: u32,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Frame, Error> {
    if !camera.valid()
        || width == 0
        || height == 0
        || !p.near.is_finite()
        || !p.far.is_finite()
        || p.near <= 0.
        || p.far <= p.near
        || !p.max_radius_px.is_finite()
        || p.max_radius_px <= 0.
        || p.max_radius_px > 4096.
        || p.max_pixel_visits == 0
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(width) * u64::from(height);
    if n > p.max_pixels as u64
        || n > 16_000_000
        || splats.len() > p.max_splats
        || splats.len() > 2_000_000
        || n.checked_mul(40)
            .and_then(|v| v.checked_add(splats.len() as u64 * 160))
            .is_none_or(|v| v > p.max_work_bytes)
    {
        return Err(Error::Limit);
    }
    let mut projected = Vec::new();
    for (i, &s) in splats.iter().enumerate() {
        if i % 1024 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if let Some(q) = project(camera, s, i, p)? {
            if q.uv[0] + q.radius >= 0.
                && q.uv[1] + q.radius >= 0.
                && q.uv[0] - q.radius < f64::from(width)
                && q.uv[1] - q.radius < f64::from(height)
            {
                projected.push(q);
            }
        }
    }
    projected.sort_unstable_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.index.cmp(&b.index)));
    let visible = projected.len();
    let mut image = vec![[0f64; 4]; n as usize];
    let mut visits = 0u64;
    for s in projected {
        if stop() {
            return Err(Error::Cancelled);
        }
        let x0 = (s.uv[0] - s.radius).floor().max(0.) as u32;
        let y0 = (s.uv[1] - s.radius).floor().max(0.) as u32;
        let x1 = (s.uv[0] + s.radius).ceil().min(f64::from(width - 1)) as u32;
        let y1 = (s.uv[1] + s.radius).ceil().min(f64::from(height - 1)) as u32;
        if x0 > x1 || y0 > y1 {
            continue;
        }
        visits = visits
            .checked_add(u64::from(x1 - x0 + 1) * u64::from(y1 - y0 + 1))
            .ok_or(Error::Limit)?;
        if visits > p.max_pixel_visits {
            return Err(Error::Limit);
        }
        for y in y0..=y1 {
            if y % 32 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            for x in x0..=x1 {
                let v = &mut image[(u64::from(y) * u64::from(width) + u64::from(x)) as usize];
                if v[3] >= 0.9999 {
                    continue;
                }
                let dx = f64::from(x) + 0.5 - s.uv[0];
                let dy = f64::from(y) + 0.5 - s.uv[1];
                let d = s.inv[0] * dx * dx + 2. * s.inv[1] * dx * dy + s.inv[2] * dy * dy;
                if d > 9. {
                    continue;
                }
                let a = (s.opacity * (-0.5 * d.max(0.)).exp()).min(0.999);
                if a < 1. / 255. {
                    continue;
                }
                let w = (1. - v[3]) * a;
                for k in 0..3 {
                    v[k] += w * s.rgb[k];
                }
                v[3] += w;
            }
        }
    }
    let mut rgba = Vec::with_capacity(n as usize * 4);
    for (i, v) in image.into_iter().enumerate() {
        if i % 65536 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        // Straight alpha for portable RGBA, transparent background.
        for k in 0..3 {
            rgba.push(if v[3] > 0. {
                (255. * (v[k] / v[3]).clamp(0., 1.)).round() as u8
            } else {
                0
            });
        }
        rgba.push((255. * v[3].clamp(0., 1.)).round() as u8);
    }
    Ok(Frame {
        rgba,
        visible,
        visits,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn camera() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 10.,
            fy: 10.,
            cx: 4.5,
            cy: 4.5,
        }
    }
    fn p() -> Policy {
        Policy {
            max_splats: 10,
            max_pixels: 81,
            max_work_bytes: 10000,
            max_pixel_visits: 1000,
            near: 0.1,
            far: 100.,
            max_radius_px: 20.,
        }
    }
    fn splat(z: f64, dc: [f64; 3]) -> Splat {
        Splat {
            center: [0., 0., z],
            scale: [0.2; 3],
            rotation_wxyz: [1., 0., 0., 0.],
            opacity: 0.9,
            dc,
        }
    }
    #[test]
    fn front_depth_order_and_transparency() {
        let a = splat(2., [2., -2., -2.]);
        let b = splat(3., [-2., -2., 2.]);
        let q = render(camera(), &[b, a], 9, 9, p(), || false).unwrap();
        let i = (4 * 9 + 4) * 4;
        assert!(q.rgba[i] > q.rgba[i + 2]);
        assert!(q.rgba[i + 3] > 240);
        assert_eq!(
            q.rgba,
            render(camera(), &[a, b], 9, 9, p(), || false).unwrap().rgba
        );
        assert_eq!(q.rgba[3], 0);
    }
    #[test]
    fn bounded_work_and_cancellation() {
        assert_eq!(
            render(
                camera(),
                &[splat(2., [0.; 3])],
                9,
                9,
                Policy {
                    max_pixel_visits: 1,
                    ..p()
                },
                || false
            )
            .unwrap_err(),
            Error::Limit
        );
        assert_eq!(
            render(camera(), &[splat(2., [0.; 3])], 9, 9, p(), || true).unwrap_err(),
            Error::Cancelled
        );
    }
}
