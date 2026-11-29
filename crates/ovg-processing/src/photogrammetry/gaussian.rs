//! Strict binary little-endian 3DGS PLY import (canonical float32 schema).
//! Converts log-scale, opacity logit and normalized quaternion to a spatial
//! primitive. Higher SH coefficients are validated but not rendered here.
use std::io::{BufRead, BufReader, Read};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_points: u64,
    pub max_bytes: u64,
    pub max_abs_coordinate: f64,
    pub max_scale: f64,
    pub max_abs_sh: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Splat {
    pub center: [f64; 3],
    pub scale: [f64; 3],
    pub rotation_wxyz: [f64; 4],
    pub opacity: f64,
    pub dc: [f64; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Summary {
    pub count: u64,
    pub degree: u8,
    pub min: [f64; 3],
    pub max: [f64; 3],
}
fn line(r: &mut impl BufRead, left: &mut usize) -> Result<String, Error> {
    let mut b = Vec::new();
    loop {
        let s = r.fill_buf()?;
        if s.is_empty() {
            return Err(Error::Invalid);
        }
        let n = s
            .iter()
            .position(|v| *v == b'\n')
            .map_or(s.len(), |i| i + 1);
        if n > *left || b.len() + n > 4096 {
            return Err(Error::Limit);
        }
        b.extend_from_slice(&s[..n]);
        *left -= n;
        let done = s[n - 1] == b'\n';
        r.consume(n);
        if done {
            return String::from_utf8(b).map_err(|_| Error::Invalid);
        }
    }
}
pub fn visit(
    reader: impl Read,
    p: Policy,
    stop: impl FnMut() -> bool,
    mut emit: impl FnMut(Splat) -> Result<(), Error>,
) -> Result<Summary, Error> {
    visit_raw(reader, p, stop, |s, _, _| emit(s))
}
/// Validated canonical rows including every SH coefficient.
pub fn visit_raw(
    reader: impl Read,
    p: Policy,
    mut stop: impl FnMut() -> bool,
    mut emit: impl FnMut(Splat, u8, &[u8]) -> Result<(), Error>,
) -> Result<Summary, Error> {
    if p.max_points == 0
        || p.max_points > 100_000_000
        || p.max_bytes < 128
        || ![p.max_abs_coordinate, p.max_scale, p.max_abs_sh]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
    {
        return Err(Error::Invalid);
    }
    let mut r = BufReader::with_capacity(65536, reader);
    let mut left = 65536usize;
    if line(&mut r, &mut left)?.trim() != "ply" {
        return Err(Error::Invalid);
    }
    let mut format = false;
    let mut count = None;
    let mut props = Vec::new();
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        let l = line(&mut r, &mut left)?;
        let w: Vec<_> = l.split_whitespace().collect();
        match w.as_slice() {
            ["comment", ..] | ["obj_info", ..] => {}
            ["format", "binary_little_endian", "1.0"] if !format && count.is_none() => {
                format = true
            }
            ["element", "vertex", n] if format && count.is_none() => {
                let n = n.parse::<u64>().map_err(|_| Error::Invalid)?;
                if n == 0 || n > p.max_points {
                    return Err(Error::Limit);
                }
                count = Some(n);
            }
            ["property", "float", name] if count.is_some() && props.len() < 62 => {
                props.push(name.to_string())
            }
            ["end_header"] => break,
            _ => return Err(Error::Invalid),
        }
    }
    let count = count.ok_or(Error::Invalid)?;
    let degree = match props.len() {
        17 => 0,
        26 => 1,
        41 => 2,
        62 => 3,
        _ => return Err(Error::Invalid),
    };
    let rest = props.len() - 17;
    let mut expected: Vec<String> = [
        "x", "y", "z", "nx", "ny", "nz", "f_dc_0", "f_dc_1", "f_dc_2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    expected.extend((0..rest).map(|i| format!("f_rest_{i}")));
    expected.extend(
        [
            "opacity", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    if props != expected {
        return Err(Error::Invalid);
    }
    let stride = props.len() * 4;
    if count
        .checked_mul(stride as u64)
        .and_then(|v| v.checked_add((65536 - left) as u64))
        .is_none_or(|v| v > p.max_bytes)
    {
        return Err(Error::Limit);
    }
    let mut row = [0u8; 248];
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for i in 0..count {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        r.read_exact(&mut row[..stride])?;
        let mut v = [0f64; 62];
        for (j, b) in row[..stride].chunks_exact(4).enumerate() {
            v[j] = f64::from(f32::from_le_bytes(b.try_into().unwrap()));
            if !v[j].is_finite() {
                return Err(Error::Invalid);
            }
        }
        let center = [v[0], v[1], v[2]];
        if center.iter().any(|x| x.abs() > p.max_abs_coordinate)
            || v[6..9 + rest].iter().any(|x| x.abs() > p.max_abs_sh)
        {
            return Err(Error::Invalid);
        }
        let k = 9 + rest;
        let opacity = if v[k] >= 0. {
            1. / (1. + (-v[k]).exp())
        } else {
            let e = v[k].exp();
            e / (1. + e)
        };
        let scale = [v[k + 1].exp(), v[k + 2].exp(), v[k + 3].exp()];
        if scale
            .iter()
            .any(|x| !x.is_finite() || *x <= 0. || *x > p.max_scale)
        {
            return Err(Error::Invalid);
        }
        let mut rotation = [v[k + 4], v[k + 5], v[k + 6], v[k + 7]];
        let norm = rotation.iter().fold(0f64, |a, &b| a.hypot(b));
        if norm <= 1e-12 || !norm.is_finite() {
            return Err(Error::Invalid);
        }
        rotation = rotation.map(|x| x / norm);
        for j in 0..3 {
            min[j] = min[j].min(center[j]);
            max[j] = max[j].max(center[j]);
        }
        emit(
            Splat {
                center,
                scale,
                rotation_wxyz: rotation,
                opacity,
                dc: [v[6], v[7], v[8]],
            },
            degree,
            &row[..stride],
        )?;
    }
    let mut tail = [0];
    if r.read(&mut tail)? != 0 {
        return Err(Error::Invalid);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(Summary {
        count,
        degree,
        min,
        max,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut b = b"ply\nformat binary_little_endian 1.0\nelement vertex 1\n".to_vec();
        for n in [
            "x", "y", "z", "nx", "ny", "nz", "f_dc_0", "f_dc_1", "f_dc_2", "opacity", "scale_0",
            "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        ] {
            b.extend(format!("property float {n}\n").as_bytes());
        }
        b.extend(b"end_header\n");
        let mut a = [0f32; 17];
        a[0] = 2.;
        a[13] = 2.;
        for v in a {
            b.extend(v.to_le_bytes());
        }
        b
    }
    fn p() -> Policy {
        Policy {
            max_points: 10,
            max_bytes: 4096,
            max_abs_coordinate: 100.,
            max_scale: 10.,
            max_abs_sh: 100.,
        }
    }
    #[test]
    fn decodes_canonical_degree_zero() {
        let b = fixture();
        let mut a = Vec::new();
        let q = visit(
            b.as_slice(),
            p(),
            || false,
            |v| {
                a.push(v);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(q.count, 1);
        assert_eq!(q.degree, 0);
        assert_eq!(a[0].center, [2., 0., 0.]);
        assert_eq!(a[0].scale, [1.; 3]);
        assert_eq!(a[0].rotation_wxyz, [1., 0., 0., 0.]);
        assert_eq!(a[0].opacity, 0.5);
    }
    #[test]
    fn rejects_truncated_and_invalid_rotation() {
        let mut b = fixture();
        assert!(visit(&b[..b.len() - 1], p(), || false, |_| Ok(())).is_err());
        let i = b.len() - 16;
        b[i..i + 4].fill(0);
        assert!(matches!(
            visit(b.as_slice(), p(), || false, |_| Ok(())),
            Err(Error::Invalid)
        ));
    }
}
