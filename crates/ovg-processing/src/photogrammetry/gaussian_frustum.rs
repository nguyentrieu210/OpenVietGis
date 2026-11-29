//! Conservative AABB rejection against perspective camera planes.
//! Bounds describe a finite support approximation, not infinite Gaussian tails.
use super::ortho::Camera;
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
}
pub fn visible(
    b: Bounds,
    c: Camera,
    width: u32,
    height: u32,
    near: f64,
    far: f64,
    pad_px: f64,
) -> Result<bool, Error> {
    if !c.valid()
        || width == 0
        || height == 0
        || !near.is_finite()
        || near <= 0.
        || !far.is_finite()
        || far <= near
        || !pad_px.is_finite()
        || pad_px < 0.
        || !(0..3).all(|i| b.min[i].is_finite() && b.max[i].is_finite() && b.min[i] <= b.max[i])
    {
        return Err(Error::Invalid);
    }
    // Planes in camera coordinates: points inside all have positive signed distance.
    let planes = [
        [0., 0., 1., -near],
        [0., 0., -1., far],
        [c.fx, 0., c.cx + pad_px, 0.],
        [-c.fx, 0., f64::from(width) + pad_px - c.cx, 0.],
        [0., c.fy, c.cy + pad_px, 0.],
        [0., -c.fy, f64::from(height) + pad_px - c.cy, 0.],
    ];
    for p in planes {
        let n: [f64; 3] =
            std::array::from_fn(|k| (0..3).map(|j| p[j] * c.world_to_camera[j][k]).sum());
        let d = p[3]
            + (0..3)
                .map(|k| n[k] * (if n[k] >= 0. { b.max[k] } else { b.min[k] } - c.center[k]))
                .sum::<f64>();
        if !d.is_finite() {
            return Err(Error::Invalid);
        }
        // Floating tolerance prevents rejecting a box on the boundary.
        let eps = 1e-9
            * (1.
                + p[3].abs()
                + (0..3)
                    .map(|k| n[k].abs() * (b.min[k].abs().max(b.max[k].abs()) + c.center[k].abs()))
                    .sum::<f64>());
        if d < -eps {
            return Ok(false);
        }
    }
    Ok(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inside_outside_and_crossing() {
        let c = Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 100.,
            fy: 100.,
            cx: 50.,
            cy: 50.,
        };
        let check = |min, max| visible(Bounds { min, max }, c, 100, 100, 0.1, 100., 2.).unwrap();
        assert!(check([-1., -1., 9.], [1., 1., 11.]));
        assert!(!check([100., 0., 9.], [101., 1., 11.]));
        assert!(check([4., 0., 9.], [7., 1., 11.]));
        assert!(!check([-1., -1., -5.], [1., 1., -4.]));
    }
}
