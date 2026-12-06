//! Bounded COLMAP text import. `parse` serves pinhole consumers and refuses lens
//! distortion; `parse_distorted` also reads OPENCV / FULL_OPENCV cameras.
//! COLMAP world is NOT a projected geographic CRS. Explicit qualified alignment required.
use super::ortho::Camera;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Unsupported,
    Limit,
    Duplicate,
    UnknownCamera,
}
#[derive(Debug, Clone, Copy)]
struct Intrinsic {
    width: u32,
    height: u32,
    fx: f64,
    fy: f64,
    cx: f64,
    cy: f64,
    d: Distortion,
}
/// OpenCV lens distortion as COLMAP writes it: radial `k` = k1..k6 (k4..k6 are the
/// rational denominator, zero for OPENCV) and tangential `p` = p1, p2.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Distortion {
    pub k: [f64; 6],
    pub p: [f64; 2],
}
impl Distortion {
    /// Pixel of world point `x` through camera `c` with this distortion.
    pub fn project(&self, c: &Camera, x: [f64; 3]) -> Option<[f64; 2]> {
        let d: [f64; 3] = std::array::from_fn(|i| x[i] - c.center[i]);
        let q = c
            .world_to_camera
            .map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2]);
        if q[2].is_nan() || q[2] <= 1e-9 {
            return None;
        }
        let (x, y) = (q[0] / q[2], q[1] / q[2]);
        let ([k1, k2, k3, k4, k5, k6], [p1, p2]) = (self.k, self.p);
        let r2 = x * x + y * y;
        let rad = (1. + r2 * (k1 + r2 * (k2 + r2 * k3))) / (1. + r2 * (k4 + r2 * (k5 + r2 * k6)));
        let xd = x * rad + 2. * p1 * x * y + p2 * (r2 + 2. * x * x);
        let yd = y * rad + p1 * (r2 + 2. * y * y) + 2. * p2 * x * y;
        let uv = [c.fx * xd + c.cx, c.fy * yd + c.cy];
        uv.iter().all(|v| v.is_finite()).then_some(uv)
    }
}
#[derive(Debug, Clone)]
pub struct View {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub camera: Camera,
}
fn num<T: std::str::FromStr>(s: Option<&str>) -> Result<T, Error> {
    s.ok_or(Error::Invalid)?.parse().map_err(|_| Error::Invalid)
}
pub fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
fn rot(q: [f64; 4]) -> Result<[[f64; 3]; 3], Error> {
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !n.is_finite() || (n - 1.).abs() > 1e-5 {
        return Err(Error::Invalid);
    }
    let [w, x, y, z] = q.map(|v| v / n);
    Ok([
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ])
}
/// Pinhole views for consumers that project without distortion (undistorted
/// images): any camera with non-zero distortion is refused as `Unsupported`.
pub fn parse(cameras: &str, images: &str, max_images: usize) -> Result<Vec<View>, Error> {
    parse_distorted(cameras, images, max_images)?
        .into_iter()
        .map(|(v, d)| {
            if d == Distortion::default() {
                Ok(v)
            } else {
                Err(Error::Unsupported)
            }
        })
        .collect()
}
/// Views with their lens distortion; project with `Distortion::project`.
pub fn parse_distorted(
    cameras: &str,
    images: &str,
    max_images: usize,
) -> Result<Vec<(View, Distortion)>, Error> {
    if max_images == 0
        || max_images > 100_000
        || cameras.len() > 16 * 1024 * 1024
        || images.len() > 128 * 1024 * 1024
    {
        return Err(Error::Limit);
    }
    let mut intr = BTreeMap::new();
    for line in cameras
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        let mut t = line.split_whitespace();
        let id: u32 = num(t.next())?;
        let model = t.next().ok_or(Error::Invalid)?;
        let width: u32 = num(t.next())?;
        let height: u32 = num(t.next())?;
        if width == 0 || height == 0 || width > 65536 || height > 65536 {
            return Err(Error::Invalid);
        }
        let n = match model {
            "SIMPLE_PINHOLE" => 3,
            "PINHOLE" => 4,
            "OPENCV" => 8,
            "FULL_OPENCV" => 12,
            _ => return Err(Error::Unsupported),
        };
        let mut v = [0f64; 12];
        for x in &mut v[..n] {
            *x = num(t.next())?;
        }
        let (fx, fy, cx, cy) = if n == 3 {
            (v[0], v[0], v[1], v[2])
        } else {
            (v[0], v[1], v[2], v[3])
        };
        // COLMAP order after fx fy cx cy: k1 k2 p1 p2 k3 k4 k5 k6.
        let d = Distortion {
            k: [v[4], v[5], v[8], v[9], v[10], v[11]],
            p: [v[6], v[7]],
        };
        let i = Intrinsic {
            width,
            height,
            fx,
            fy,
            cx,
            cy,
            d,
        };
        if t.next().is_some() || !v.iter().all(|v| v.is_finite()) || fx <= 0. || fy <= 0. {
            return Err(Error::Invalid);
        }
        if intr.insert(id, i).is_some() {
            return Err(Error::Duplicate);
        }
        if intr.len() > max_images {
            return Err(Error::Limit);
        }
    }
    let mut lines = images.lines();
    let mut result = Vec::new();
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if result.len() >= max_images {
            return Err(Error::Limit);
        }
        let mut t = line.split_whitespace();
        let id: u32 = num(t.next())?;
        let q = [
            num(t.next())?,
            num(t.next())?,
            num(t.next())?,
            num(t.next())?,
        ];
        let trans: [f64; 3] = [num(t.next())?, num(t.next())?, num(t.next())?];
        let cid: u32 = num(t.next())?;
        let name = t.next().ok_or(Error::Invalid)?;
        if t.next().is_some() || !safe_name(name) || !trans.iter().all(|v| v.is_finite()) {
            return Err(Error::Invalid);
        }
        if !ids.insert(id) || !names.insert(name) {
            return Err(Error::Duplicate);
        }
        let i = intr.get(&cid).ok_or(Error::UnknownCamera)?;
        let r = rot(q)?;
        let center = std::array::from_fn(|j| -(0..3).map(|k| r[k][j] * trans[k]).sum::<f64>());
        let camera = Camera {
            world_to_camera: r,
            center,
            fx: i.fx,
            fy: i.fy,
            cx: i.cx,
            cy: i.cy,
        };
        if !camera.valid() {
            return Err(Error::Invalid);
        }
        // COLMAP stores a second line of X Y POINT3D_ID triples (possibly empty).
        let mut observations = lines.next().ok_or(Error::Invalid)?.split_whitespace();
        while let Some(x) = observations.next() {
            let x: f64 = num(Some(x))?;
            let y: f64 = num(observations.next())?;
            let point: i64 = num(observations.next())?;
            if !x.is_finite() || !y.is_finite() || point < -1 {
                return Err(Error::Invalid);
            }
        }
        result.push((
            View {
                id,
                name: name.into(),
                width: i.width,
                height: i.height,
                camera,
            },
            i.d,
        ));
    }
    if result.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(result)
}
/// Explicit similarity from reconstruction coordinates to project metric coordinates.
/// Host must establish scale, rotation, offset and independent control accuracy.
#[derive(Debug, Clone, Copy)]
pub struct Alignment {
    pub scale: f64,
    pub rotation: [[f64; 3]; 3],
    pub offset: [f64; 3],
}
impl Alignment {
    /// Shift only: coordinates already in the target CRS, stored relative to `offset`.
    pub fn translation(offset: [f64; 3]) -> Self {
        Self {
            scale: 1.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset,
        }
    }
}
pub fn align(view: &View, a: Alignment) -> Result<Camera, Error> {
    if !a.scale.is_finite() || a.scale <= 0. {
        return Err(Error::Invalid);
    }
    let check = Camera {
        world_to_camera: a.rotation,
        center: a.offset,
        fx: 1.,
        fy: 1.,
        cx: 0.,
        cy: 0.,
    };
    if !check.valid() {
        return Err(Error::Invalid);
    }
    let c = view.camera;
    let center = std::array::from_fn(|i| {
        a.offset[i] + a.scale * (0..3).map(|j| a.rotation[i][j] * c.center[j]).sum::<f64>()
    });
    let r = std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            (0..3)
                .map(|k| c.world_to_camera[i][k] * a.rotation[j][k])
                .sum::<f64>()
        })
    });
    let camera = Camera {
        center,
        world_to_camera: r,
        ..c
    };
    if !camera.valid() {
        return Err(Error::Invalid);
    }
    Ok(camera)
}
#[cfg(test)]
mod tests {
    use super::*;
    const C: &str = "1 PINHOLE 100 80 50 51 49 39\n";
    #[test]
    fn imports_world_to_camera_and_alignment() {
        let v = parse(C, "1 1 0 0 0 1 2 3 1 image.jpg\n\n", 10).unwrap();
        assert_eq!(v[0].camera.center, [-1., -2., -3.]);
        let c = align(
            &v[0],
            Alignment {
                scale: 2.,
                rotation: [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
                offset: [10., 20., 30.],
            },
        )
        .unwrap();
        assert_eq!(c.center, [14., 18., 24.]);
        assert_eq!(
            c.world_to_camera,
            [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]]
        );
    }
    #[test]
    fn rejects_distortion_and_path_traversal() {
        assert!(matches!(
            parse("1 SIMPLE_RADIAL 100 80 50 49 39 0.1", "", 10),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            parse(C, "1 1 0 0 0 0 0 0 1 ../a.jpg\n\n", 10),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            parse(C, "1 0 0 0 0 0 0 0 1 a.jpg\n\n", 10),
            Err(Error::Invalid)
        ));
    }
    #[test]
    fn opencv_cameras_parse_and_project_like_the_optimizer() {
        let img = "1 0.5 0.5 -0.5 0.5 0.4 -0.5 6 1 a.jpg\n\n";
        let (fx, fy, cx, cy) = (3000., 3001.5, 2000.5, 1499.25);
        let k = super::super::camera_opt::Intrinsics {
            f: fx,
            aspect: fy / fx,
            cx,
            cy,
            k: [-0.12, 0.05, -0.01],
            p: [0.001, -0.0007],
        };
        let full = format!(
            "1 FULL_OPENCV 4000 3000 {fx} {fy} {cx} {cy} -0.12 0.05 0.001 -0.0007 -0.01 0 0 0"
        );
        let opencv = format!("1 OPENCV 4000 3000 {fx} {fy} {cx} {cy} -0.12 0.05 0.001 -0.0007");
        // Pinhole consumers refuse distortion; zero distortion is plain pinhole.
        assert_eq!(parse(&full, img, 10).err(), Some(Error::Unsupported));
        assert_eq!(parse(&opencv, img, 10).err(), Some(Error::Unsupported));
        let zero = format!("1 OPENCV 4000 3000 {fx} {fy} {cx} {cy} 0 0 0 0");
        assert_eq!(parse(&zero, img, 10).unwrap()[0].camera.fy, fy);
        assert_eq!(
            parse_distorted(&format!("{opencv} 0.1"), img, 10).err(),
            Some(Error::Invalid)
        );
        let (v, d) = parse_distorted(&full, img, 10).unwrap().remove(0);
        assert_eq!(
            (d.k, d.p),
            ([-0.12, 0.05, -0.01, 0., 0., 0.], [0.001, -0.0007])
        );
        let (_, o) = parse_distorted(&opencv, img, 10).unwrap().remove(0);
        assert_eq!(o.k, [-0.12, 0.05, 0., 0., 0., 0.]);
        let c = v.camera;
        let mut worst = 0f64;
        for i in 0..50 {
            let s = f64::from(i);
            let x = [s.sin() * 3., (s * 0.7).cos() * 2., 9. + s * 0.1];
            let x = std::array::from_fn(|j| {
                c.center[j] + (0..3).map(|r| c.world_to_camera[r][j] * x[r]).sum::<f64>()
            });
            let a = d.project(&c, x).unwrap();
            let xc = std::array::from_fn(|r| {
                (0..3)
                    .map(|j| c.world_to_camera[r][j] * (x[j] - c.center[j]))
                    .sum()
            });
            let b = k.project(xc).unwrap();
            worst = worst.max((a[0] - b[0]).hypot(a[1] - b[1]));
        }
        assert!(worst < 1e-9, "{worst}");
        // Rational k4..k6 divide the radial term.
        let r = Distortion {
            k: [0.1, 0., 0., 0.2, 0., 0.],
            p: [0.; 2],
        };
        let pin = Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 100.,
            fy: 100.,
            cx: 0.,
            cy: 0.,
        };
        let uv = r.project(&pin, [0.5, 0., 1.]).unwrap();
        assert!((uv[0] - 50. * 1.025 / 1.05).abs() < 1e-12 && uv[1] == 0.);
        assert_eq!(r.project(&pin, [0.5, 0., -1.]), None);
    }
    #[test]
    fn empty_observation_line_and_duplicate_name() {
        assert_eq!(
            parse(
                C,
                "1 1 0 0 0 0 0 0 1 a.jpg\n\n2 1 0 0 0 0 0 0 1 b.jpg\n1 2 -1\n",
                10
            )
            .unwrap()
            .len(),
            2
        );
        assert!(matches!(
            parse(
                C,
                "1 1 0 0 0 0 0 0 1 a.jpg\n\n2 1 0 0 0 0 0 0 1 a.jpg\n\n",
                10
            ),
            Err(Error::Duplicate)
        ));
    }
}
