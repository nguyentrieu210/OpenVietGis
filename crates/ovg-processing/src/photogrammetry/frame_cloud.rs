//! SPEC 100 slice 2: a dense cloud in the local east/north/up frame of a
//! "Tối ưu camera" run, rewritten point by point into a product CRS.
//!
//! Every point goes through `Frame::from_local` in f64, so no similarity
//! approximation of the earth's curvature or the projection enters products.
//! Points are stored relative to a whole-metre origin, so float32 keeps
//! millimetre precision, and the returned translation-only `Alignment` lets
//! the existing DSM, DTM, LAS and contour code read the cloud unchanged.
use super::{
    colmap_model::Alignment,
    fused_ply,
    geodesy::{Crs, Frame, Geoid},
};
use std::{
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

/// float32 spacing is 1 mm at 8192 m: points farther from the origin are refused.
pub const MAX_OFFSET_M: f64 = 8192.;
const COUNT_DIGITS: usize = 10;

#[derive(Debug)]
pub enum Error {
    /// The CRS or height kind cannot be reached (for example no geoid grid).
    Crs,
    /// A point lies more than `MAX_OFFSET_M` from the origin.
    Extent,
    Cloud(fused_ply::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Writes `output` (vertex-only binary PLY, xyz + rgb) in `crs` minus the
/// returned alignment offset. `output` must not exist; on error it may be partial
/// and the caller removes it.
pub fn to_product_crs(
    input: impl Read,
    output: &Path,
    frame: &Frame,
    crs: Crs,
    geoid: Geoid<'_>,
    policy: fused_ply::Policy,
    cancelled: impl FnMut() -> bool,
) -> Result<(Alignment, fused_ply::Summary), Error> {
    let origin = frame
        .from_local(crs, [0.; 3], geoid)
        .map_err(|_| Error::Crs)?
        .map(f64::round);
    let mut w = BufWriter::new(File::options().write(true).create_new(true).open(output)?);
    let head = format!(
        "ply\nformat binary_little_endian 1.0\ncomment crs EPSG:{}\nelement vertex ",
        crs.epsg
    );
    // The count is patched in place once known; leading zeros parse as usual.
    write!(
        w,
        "{head}{:0digits$}\nproperty float x\nproperty float y\nproperty float z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
        0,
        digits = COUNT_DIGITS
    )?;
    let mut failed = None;
    let summary = fused_ply::visit_rgb(input, policy, cancelled, |xyz, rgb| {
        let q = match frame.from_local(crs, xyz, geoid) {
            Ok(q) => q,
            Err(_) => {
                failed = Some(Error::Crs);
                return Err(fused_ply::Error::Invalid);
            }
        };
        let d: [f64; 3] = std::array::from_fn(|i| q[i] - origin[i]);
        if d.iter().any(|v| v.abs() > MAX_OFFSET_M) {
            failed = Some(Error::Extent);
            return Err(fused_ply::Error::Invalid);
        }
        for v in d {
            w.write_all(&(v as f32).to_le_bytes())?;
        }
        w.write_all(&rgb)?;
        Ok(())
    })
    .map_err(|e| failed.take().unwrap_or(Error::Cloud(e)))?;
    let mut f = w.into_inner().map_err(|e| e.into_error())?;
    f.seek(SeekFrom::Start(head.len() as u64))?;
    write!(f, "{:0digits$}", summary.count, digits = COUNT_DIGITS)?;
    f.sync_all()?;
    let alignment = Alignment {
        scale: 1.,
        rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        offset: origin,
    };
    Ok((alignment, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photogrammetry::{
        geodesy::{Datum, Height},
        vertical_grid::Grid,
    };

    fn ply(points: &[([f64; 3], [u8; 3])]) -> Vec<u8> {
        let mut b = format!(
            "ply\nformat binary_little_endian 1.0\nelement vertex {}\nproperty float x\nproperty float y\n\
             property float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
            points.len()
        )
        .into_bytes();
        for (p, c) in points {
            for v in p {
                b.extend((*v as f32).to_le_bytes());
            }
            b.extend(c);
        }
        b
    }
    fn policy() -> fused_ply::Policy {
        fused_ply::Policy {
            max_points: 1_000,
            max_bytes: 1 << 20,
            max_abs_coordinate: 1e7,
        }
    }
    fn frame() -> Frame {
        Frame {
            datum: Datum::Wgs84,
            height: Height::Ellipsoidal,
            origin: [105.8, 21.0, 20.],
        }
    }
    /// Local points across a 4 km block: the ENU plane and the projection differ
    /// here by decimetres (earth curvature), so a similarity would not do.
    fn block() -> Vec<([f64; 3], [u8; 3])> {
        (0..9)
            .map(|i| {
                let (e, n) = (
                    (i % 3) as f64 * 2000. - 2000.,
                    (i / 3) as f64 * 2000. - 2000.,
                );
                ([e, n, 5. * i as f64], [i as u8, 2, 3])
            })
            .collect()
    }
    fn convert(crs: Crs, g: Geoid<'_>) -> (Vec<[f64; 3]>, Vec<[u8; 3]>, Alignment) {
        let out =
            std::env::temp_dir().join(format!("ovg-frame-cloud-{}.ply", uuid::Uuid::new_v4()));
        let (a, s) = to_product_crs(
            ply(&block()).as_slice(),
            &out,
            &frame(),
            crs,
            g,
            policy(),
            || false,
        )
        .unwrap();
        assert_eq!(s.count, 9);
        let (mut p, mut c) = (Vec::new(), Vec::new());
        let back = fused_ply::visit_rgb(
            File::open(&out).unwrap(),
            policy(),
            || false,
            |xyz, rgb| {
                p.push(std::array::from_fn(|i| xyz[i] + a.offset[i]));
                c.push(rgb);
                Ok(())
            },
        )
        .unwrap();
        std::fs::remove_file(&out).unwrap();
        assert_eq!(back.count, 9);
        (p, c, a)
    }

    #[test]
    fn every_point_matches_from_local_to_a_millimetre() {
        let utm = Crs {
            epsg: 32648,
            height: Height::Ellipsoidal,
        };
        let (p, c, a) = convert(utm, None);
        assert_eq!(a.scale, 1.);
        assert!(a.offset.iter().all(|v| v.fract() == 0.));
        for ((q, rgb), (v, want)) in p.iter().zip(&c).zip(block()) {
            let t = frame().from_local(utm, v, None).unwrap();
            assert!((0..3).all(|i| (q[i] - t[i]).abs() <= 1e-3), "{q:?} {t:?}");
            assert_eq!(*rgb, want);
        }
        // Curvature: 2.8 km out, the tangent plane is about 0.63 m above the ellipsoid.
        let rise = p[0][2] - frame().origin[2];
        assert!((0.5..0.8).contains(&rise), "{rise}");
    }

    #[test]
    fn orthometric_heights_use_the_geoid_grid() {
        let ortho = Crs {
            epsg: 32648,
            height: Height::Orthometric,
        };
        let separation = [-20f32, -22., -24., -26.];
        let grid = Grid {
            west: 105.5,
            south: 20.5,
            dx: 1.,
            dy: 1.,
            width: 2,
            height: 2,
            separation: &separation,
            sigma_m: 0.,
        };
        let out =
            std::env::temp_dir().join(format!("ovg-frame-cloud-{}.ply", uuid::Uuid::new_v4()));
        let r = to_product_crs(
            ply(&block()).as_slice(),
            &out,
            &frame(),
            ortho,
            None,
            policy(),
            || false,
        );
        assert!(matches!(r, Err(Error::Crs)));
        let _ = std::fs::remove_file(&out);
        let (p, _, _) = convert(ortho, Some(&grid));
        let (e, _, _) = convert(
            Crs {
                height: Height::Ellipsoidal,
                ..ortho
            },
            None,
        );
        for (i, (q, v)) in p.iter().zip(block()).enumerate() {
            let t = frame().from_local(ortho, v.0, Some(&grid)).unwrap();
            assert!((q[2] - t[2]).abs() <= 1e-3, "{i}: {} {}", q[2], t[2]);
            // H = h - N with N between -22 and -24 m around (105.8, 21.0).
            assert!(
                (21.0..25.).contains(&(q[2] - e[i][2])),
                "{}",
                q[2] - e[i][2]
            );
        }
    }

    #[test]
    fn points_beyond_the_float_range_are_refused() {
        let far = vec![
            ([0., 0., 0.], [0; 3]),
            ([MAX_OFFSET_M + 100., 0., 0.], [0; 3]),
        ];
        let out =
            std::env::temp_dir().join(format!("ovg-frame-cloud-{}.ply", uuid::Uuid::new_v4()));
        let utm = Crs {
            epsg: 32648,
            height: Height::Ellipsoidal,
        };
        let r = to_product_crs(
            ply(&far).as_slice(),
            &out,
            &frame(),
            utm,
            None,
            policy(),
            || false,
        );
        assert!(matches!(r, Err(Error::Extent)));
        std::fs::remove_file(&out).unwrap();
    }
}
