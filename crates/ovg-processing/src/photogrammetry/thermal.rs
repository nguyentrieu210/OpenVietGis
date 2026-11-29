//! Bounded thermal-raster processing after vendor radiometric conversion.
//! DN-to-temperature calibration must be explicitly provided and independently
//! verified. No apparent-temperature correction from ordinary JPEG color.
#[derive(Debug, Clone, Copy)]
pub struct Calibration {
    pub gain_kelvin_per_dn: f64,
    pub offset_kelvin: f64,
    pub nodata: u16,
    pub min_kelvin: f64,
    pub max_kelvin: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub count: u64,
    pub valid: u64,
    pub hot: u64,
    pub min_c: Option<f32>,
    pub max_c: Option<f32>,
    pub mean_c: Option<f64>,
}
pub fn convert(
    dn: &[u16],
    width: u32,
    height: u32,
    c: Calibration,
    threshold_c: f64,
    max_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<(Vec<f32>, Summary), Error> {
    let n = u64::from(width) * u64::from(height);
    if width == 0
        || height == 0
        || n != dn.len() as u64
        || !c.gain_kelvin_per_dn.is_finite()
        || c.gain_kelvin_per_dn <= 0.
        || ![c.offset_kelvin, c.min_kelvin, c.max_kelvin, threshold_c]
            .iter()
            .all(|v| v.is_finite())
        || c.min_kelvin <= 0.
        || c.max_kelvin > 5000.
        || c.min_kelvin >= c.max_kelvin
    {
        return Err(Error::Invalid);
    }
    if n > 16_000_000 || n * 4 > max_bytes {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(n as usize);
    let mut q = Summary {
        count: n,
        valid: 0,
        hot: 0,
        min_c: None,
        max_c: None,
        mean_c: None,
    };
    let mut sum = 0.;
    for (i, &v) in dn.iter().enumerate() {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let k = f64::from(v) * c.gain_kelvin_per_dn + c.offset_kelvin;
        if v == c.nodata || k < c.min_kelvin || k > c.max_kelvin {
            out.push(f32::NAN);
            continue;
        }
        let t = k - 273.15;
        let z = t as f32;
        out.push(z);
        q.valid += 1;
        if t >= threshold_c {
            q.hot += 1;
        }
        sum += t;
        q.min_c = Some(q.min_c.map_or(z, |x| x.min(z)));
        q.max_c = Some(q.max_c.map_or(z, |x| x.max(z)));
    }
    if q.valid > 0 {
        q.mean_c = Some(sum / q.valid as f64);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok((out, q))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conversion_and_nodata() {
        let c = Calibration {
            gain_kelvin_per_dn: 0.1,
            offset_kelvin: 0.,
            nodata: 0,
            min_kelvin: 200.,
            max_kelvin: 400.,
        };
        let (z, q) = convert(&[3000, 0, 3200], 3, 1, c, 40., 12, || false).unwrap();
        assert!((z[0] - 26.85).abs() < 0.001);
        assert!(z[1].is_nan());
        assert_eq!((q.valid, q.hot), (2, 1));
        assert!(convert(&[3000], 1, 1, c, 40., 3, || false).is_err());
    }
}
