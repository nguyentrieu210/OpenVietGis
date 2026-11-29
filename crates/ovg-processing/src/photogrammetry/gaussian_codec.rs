//! Internal fixed-stride Gaussian codec. Geometry/logits/quaternion are
//! lossless float32; all SH coefficients use signed 16-bit quantization.
//! Normal fields are omitted (not used in Gaussian rasterization).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
}
pub fn coefficients(degree: u8) -> Result<usize, Error> {
    if degree > 3 {
        return Err(Error::Invalid);
    }
    Ok(3 * (usize::from(degree) + 1).pow(2))
}
pub fn stride(degree: u8) -> Result<usize, Error> {
    Ok(44 + 2 * coefficients(degree)?)
}
pub fn encode(row: &[u8], degree: u8, step: f32, out: &mut Vec<u8>) -> Result<(), Error> {
    let n = coefficients(degree)?;
    if row.len() != (14 + n) * 4 || !step.is_finite() || step <= 0. {
        return Err(Error::Invalid);
    }
    let v = |i: usize| f32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().unwrap());
    if row
        .chunks_exact(4)
        .any(|b| !f32::from_le_bytes(b.try_into().unwrap()).is_finite())
    {
        return Err(Error::Invalid);
    }
    let mut b = Vec::with_capacity(stride(degree)?);
    b.extend(&row[..12]);
    b.extend(&row[(6 + n) * 4..]);
    for i in 6..6 + n {
        let q = (f64::from(v(i)) / f64::from(step)).round();
        if !(-32767. ..=32767.).contains(&q) {
            return Err(Error::Limit);
        }
        b.extend((q as i16).to_le_bytes());
    }
    out.extend(b);
    Ok(())
}
pub fn decode(row: &[u8], degree: u8, step: f32, out: &mut Vec<u8>) -> Result<(), Error> {
    let n = coefficients(degree)?;
    if row.len() != stride(degree)? || !step.is_finite() || step <= 0. {
        return Err(Error::Invalid);
    }
    if row[..44]
        .chunks_exact(4)
        .any(|b| !f32::from_le_bytes(b.try_into().unwrap()).is_finite())
    {
        return Err(Error::Invalid);
    }
    let mut b = Vec::with_capacity((14 + n) * 4);
    b.extend(&row[..12]);
    b.extend([0; 12]);
    for q in row[44..].chunks_exact(2) {
        let q = i16::from_le_bytes(q.try_into().unwrap());
        if q == i16::MIN {
            return Err(Error::Invalid);
        }
        let v = f32::from(q) * step;
        if !v.is_finite() {
            return Err(Error::Invalid);
        }
        b.extend(v.to_le_bytes());
    }
    b.extend(&row[12..44]);
    out.extend(b);
    Ok(())
}
pub fn ply_header(count: u64, degree: u8) -> Result<Vec<u8>, Error> {
    let n = coefficients(degree)?;
    if count == 0 || count > 100_000_000 {
        return Err(Error::Limit);
    }
    let mut names: Vec<String> = [
        "x", "y", "z", "nx", "ny", "nz", "f_dc_0", "f_dc_1", "f_dc_2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    names.extend((0..n - 3).map(|i| format!("f_rest_{i}")));
    names.extend(
        [
            "opacity", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    let mut s = format!("ply\nformat binary_little_endian 1.0\nelement vertex {count}\n");
    for name in names {
        s.push_str(&format!("property float {name}\n"));
    }
    s.push_str("end_header\n");
    Ok(s.into_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn degree_three_roundtrip() {
        let mut f = [0f32; 62];
        f[0] = 123.5;
        f[58] = 1.;
        for v in &mut f[6..54] {
            *v = 0.12345;
        }
        let raw: Vec<_> = f.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut c = Vec::new();
        encode(&raw, 3, 0.001, &mut c).unwrap();
        assert_eq!(c.len(), 140);
        let mut b = Vec::new();
        decode(&c, 3, 0.001, &mut b).unwrap();
        assert_eq!(&b[..12], &raw[..12]);
        assert_eq!(&b[216..], &raw[216..]);
        for q in b[24..216].chunks_exact(4) {
            assert!((f32::from_le_bytes(q.try_into().unwrap()) - 0.12345).abs() <= 0.000501);
        }
        assert_eq!(encode(&raw, 3, 1e-9, &mut Vec::new()), Err(Error::Limit));
    }
}
