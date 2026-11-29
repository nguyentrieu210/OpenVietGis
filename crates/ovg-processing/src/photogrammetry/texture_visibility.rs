//! Visibility-qualified texture sampling from aligned undistorted images
//! and camera-Z depth maps. Strict four-tap support avoids blending across
//! missing depth and foreground discontinuities. No inferred hidden color.
use super::ortho::Camera;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
pub struct View<'a> {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub rgb: &'a [u8],
    pub depth: &'a [f32],
    /// Trusted radiometric correction in linear-light RGB; default [1;3].
    pub gain: [f64; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub min_cos: f64,
    pub absolute_z_tolerance: f64,
    pub relative_z_tolerance: f64,
    pub max_color_delta: f64,
    pub min_views: usize,
    pub max_views: usize,
    pub max_source_bytes: u64,
}
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub rgb: [u8; 3],
    pub views: usize,
    pub best_view: usize,
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
fn linear(v: u8) -> f64 {
    let x = f64::from(v) / 255.;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn srgb(x: f64) -> u8 {
    let x = x.clamp(0., 1.);
    let y = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (y * 255.).round() as u8
}
pub struct Sampler<'a> {
    views: &'a [View<'a>],
    policy: Policy,
}
impl<'a> Sampler<'a> {
    pub fn new(views: &'a [View<'a>], p: Policy) -> Result<Self, Error> {
        if views.is_empty()
            || views.len() > 256
            || p.min_views == 0
            || p.max_views < p.min_views
            || p.max_views > 16
            || !p.min_cos.is_finite()
            || !(0. ..=1.).contains(&p.min_cos)
            || !p.absolute_z_tolerance.is_finite()
            || p.absolute_z_tolerance <= 0.
            || !p.relative_z_tolerance.is_finite()
            || !(0. ..=0.1).contains(&p.relative_z_tolerance)
            || !p.max_color_delta.is_finite()
            || !(0. ..=1.).contains(&p.max_color_delta)
        {
            return Err(Error::Invalid);
        }
        let mut bytes = 0u64;
        for v in views {
            let n = u64::from(v.width) * u64::from(v.height);
            if !v.camera.valid()
                || v.width < 2
                || v.height < 2
                || n > 80_000_000
                || v.rgb.len() as u64 != 3 * n
                || v.depth.len() as u64 != n
                || !v
                    .gain
                    .iter()
                    .all(|x| x.is_finite() && (0.25..=4.).contains(x))
            {
                return Err(Error::Invalid);
            }
            bytes = bytes.checked_add(n * 7).ok_or(Error::Limit)?;
        }
        if bytes > p.max_source_bytes {
            return Err(Error::Limit);
        }
        Ok(Self { views, policy: p })
    }
    pub fn view_count(&self) -> usize {
        self.views.len()
    }
    /// Origin-relative subtraction retains precision for projected CRS coordinates.
    /// Normal points toward the visible side of the surface.
    fn candidate(
        &self,
        v: &View<'_>,
        origin: [f64; 3],
        point: [f64; 3],
        normal: [f64; 3],
    ) -> Option<(f64, [f64; 3])> {
        let p = self.policy;
        let c = v.camera;
        let d: [f64; 3] = std::array::from_fn(|i| (origin[i] - c.center[i]) + point[i]);
        let dist = norm(d);
        if !dist.is_finite() || dist <= 1e-9 {
            return None;
        }
        let cos = -dot(normal, d) / dist;
        if !cos.is_finite() || cos <= p.min_cos {
            return None;
        }
        let q = c.world_to_camera.map(|r| dot(r, d));
        if !q.iter().all(|x| x.is_finite()) || q[2] <= 1e-9 {
            return None;
        }
        let u = c.fx * q[0] / q[2] + c.cx;
        let w = c.fy * q[1] / q[2] + c.cy;
        if !u.is_finite()
            || !w.is_finite()
            || u < 0.
            || w < 0.
            || u >= f64::from(v.width - 1)
            || w >= f64::from(v.height - 1)
        {
            return None;
        }
        let x = u.floor() as usize;
        let y = w.floor() as usize;
        let fx = u - x as f64;
        let fy = w - y as f64;
        let ids = [
            y * v.width as usize + x,
            y * v.width as usize + x + 1,
            (y + 1) * v.width as usize + x,
            (y + 1) * v.width as usize + x + 1,
        ];
        let weights = [
            (1. - fx) * (1. - fy),
            fx * (1. - fy),
            (1. - fx) * fy,
            fx * fy,
        ];
        let tolerance = p.absolute_z_tolerance + p.relative_z_tolerance * q[2];
        // Reject both foreground occlusion and mismatched depth (including holes).
        for &i in &ids {
            let z = f64::from(v.depth[i]);
            if !z.is_finite() || z <= 0. || (z - q[2]).abs() > tolerance {
                return None;
            }
        }
        let color: [f64; 3] = std::array::from_fn(|k| {
            (0..4)
                .map(|j| weights[j] * linear(v.rgb[ids[j] * 3 + k]))
                .sum::<f64>()
                * v.gain[k]
        });
        let resolution = c.fx.hypot(c.fy) / q[2];
        let border = u
            .min(w)
            .min(f64::from(v.width - 1) - u)
            .min(f64::from(v.height - 1) - w);
        let weight = cos * cos * resolution * resolution * (border / 8.).clamp(0.01, 1.);
        if !weight.is_finite() || weight <= 0. || !color.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some((weight, color.map(|v| v.clamp(0., 1.))))
    }
    pub fn sample(
        &self,
        origin: [f64; 3],
        point: [f64; 3],
        normal: [f64; 3],
    ) -> Result<Option<Sample>, Error> {
        if !origin
            .iter()
            .chain(&point)
            .chain(&normal)
            .all(|v| v.is_finite())
            || (norm(normal) - 1.).abs() > 1e-6
        {
            return Err(Error::Invalid);
        }
        let mut candidates = Vec::new();
        for (i, v) in self.views.iter().enumerate() {
            if let Some((weight, color)) = self.candidate(v, origin, point, normal) {
                candidates.push((i, weight, color));
            }
        }
        candidates.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let Some(&(best, scale, reference)) = candidates.first() else {
            return Ok(None);
        };
        let mut sum = [0.; 3];
        let (mut weight, mut count) = (0., 0usize);
        for (_, w, color) in candidates {
            if (0..3).any(|k| (color[k] - reference[k]).abs() > self.policy.max_color_delta) {
                continue;
            }
            let w = w / scale;
            for k in 0..3 {
                sum[k] += color[k] * w;
            }
            weight += w;
            count += 1;
            if count >= self.policy.max_views {
                break;
            }
        }
        if count < self.policy.min_views || weight <= 0. {
            return Ok(None);
        }
        Ok(Some(Sample {
            rgb: sum.map(|v| srgb(v / weight)),
            views: count,
            best_view: best,
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn c() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 10.,
            fy: 10.,
            cx: 1.5,
            cy: 1.5,
        }
    }
    fn p() -> Policy {
        Policy {
            min_cos: 0.1,
            absolute_z_tolerance: 0.01,
            relative_z_tolerance: 0.,
            max_color_delta: 1.,
            min_views: 1,
            max_views: 2,
            max_source_bytes: 4096,
        }
    }
    fn view<'a>(rgb: &'a [u8], depth: &'a [f32]) -> View<'a> {
        View {
            camera: c(),
            width: 4,
            height: 4,
            rgb,
            depth,
            gain: [1.; 3],
        }
    }
    #[test]
    fn foreground_and_backface_are_rejected() {
        let a = view(&[255; 48], &[2.; 16]);
        let b = view(&[0; 48], &[5.; 16]);
        let views = [a, b];
        let s = Sampler::new(&views, p()).unwrap();
        let q = s
            .sample([0.; 3], [0., 0., 5.], [0., 0., -1.])
            .unwrap()
            .unwrap();
        assert_eq!(q.rgb, [0; 3]);
        assert_eq!(q.best_view, 1);
        assert!(s
            .sample([0.; 3], [0., 0., 5.], [0., 0., 1.])
            .unwrap()
            .is_none());
    }
    #[test]
    fn blends_in_linear_light_and_requires_depth_support() {
        let views = [view(&[255; 48], &[5.; 16]), view(&[0; 48], &[5.; 16])];
        let s = Sampler::new(&views, p()).unwrap();
        let q = s
            .sample([0.; 3], [0., 0., 5.], [0., 0., -1.])
            .unwrap()
            .unwrap();
        assert_eq!(q.rgb, [188; 3]);
        assert_eq!(q.views, 2);
        let mut d = [5.; 16];
        d[5] = f32::NAN;
        let views = [view(&[255; 48], &d)];
        let s = Sampler::new(&views, p()).unwrap();
        assert!(s
            .sample([0.; 3], [0., 0., 5.], [0., 0., -1.])
            .unwrap()
            .is_none());
    }
}
