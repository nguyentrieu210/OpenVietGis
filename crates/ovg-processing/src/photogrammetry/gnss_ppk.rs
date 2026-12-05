//! Import RTKLIB GPST solution rows (week/TOW or calendar time; ECEF, or LLH on
//! the WGS 84 ellipsoid with ellipsoidal heights). No ambiguity solver.
//! ECEF frame/epoch, base station calibration and camera event clock must be
//! qualified externally. No implicit UTC offset or antenna-to-camera correction.
use super::geodesy::{enu_axes, geodetic_to_ecef};
use super::gnss::{Fix, Quality};
use std::io::BufRead;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Time,
    Quality,
    Io,
}
#[derive(Debug, Clone, Copy)]
pub struct Epoch {
    pub time_ns: i64,
    pub ecef: [f64; 3],
    pub covariance: [[f64; 3]; 3],
    pub quality: Quality,
    pub satellites: u8,
    pub age_s: f64,
    pub ratio: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_epochs: usize,
    pub max_bytes: u64,
    pub min_satellites: u8,
    pub max_age_s: f64,
    pub min_fixed_ratio: f64,
}
/// GPST nanoseconds since GPS epoch, exact decimal arithmetic (no f64 time).
pub fn gps_time(week: u32, tow: &str) -> Result<i64, Error> {
    if week > 10000 || tow.is_empty() || tow.len() > 20 {
        return Err(Error::Time);
    }
    let (sec, frac) = tow.split_once('.').unwrap_or((tow, ""));
    if sec.is_empty()
        || !sec.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 9
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || tow.ends_with('.')
    {
        return Err(Error::Time);
    }
    let s = sec.parse::<i64>().map_err(|_| Error::Time)?;
    if s >= 604800 {
        return Err(Error::Time);
    }
    let f = if frac.is_empty() {
        0
    } else {
        frac.parse::<i64>().map_err(|_| Error::Time)? * 10i64.pow(9 - frac.len() as u32)
    };
    i64::from(week)
        .checked_mul(604800)
        .and_then(|v| v.checked_add(s))
        .and_then(|v| v.checked_mul(1_000_000_000))
        .and_then(|v| v.checked_add(f))
        .ok_or(Error::Time)
}
/// GPST nanoseconds from RTKLIB calendar time `YYYY/MM/DD hh:mm:ss.sss` (GPST).
pub fn calendar_time(date: &str, time: &str) -> Result<i64, Error> {
    let d: Vec<i64> = date
        .split('/')
        .map(|v| v.parse().map_err(|_| Error::Time))
        .collect::<Result<_, _>>()?;
    let (hm, sec) = time.rsplit_once(':').ok_or(Error::Time)?;
    let hm: Vec<i64> = hm
        .split(':')
        .map(|v| v.parse().map_err(|_| Error::Time))
        .collect::<Result<_, _>>()?;
    let [y, m, day] = d[..] else {
        return Err(Error::Time);
    };
    let [h, mi] = hm[..] else {
        return Err(Error::Time);
    };
    if !(1980..=2200).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&h)
        || !(0..60).contains(&mi)
    {
        return Err(Error::Time);
    }
    // Days from civil (proleptic Gregorian), relative to 1980-01-06 (GPS epoch).
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * yy + yy / 4 - yy / 100 + yy / 400 + (153 * mm + 2) / 5 + day - 1 - 723_125;
    let s = gps_time(0, sec)?;
    if days < 0 || s >= 60_000_000_000 {
        return Err(Error::Time);
    }
    Ok((days * 86_400 + h * 3600 + mi * 60) * 1_000_000_000 + s)
}
fn number(s: &str) -> Result<f64, Error> {
    let v = s.parse::<f64>().map_err(|_| Error::Invalid)?;
    if !v.is_finite() {
        return Err(Error::Invalid);
    }
    Ok(v)
}
fn covariance(sd: [f64; 3], cross: [f64; 3]) -> Result<[[f64; 3]; 3], Error> {
    if sd.iter().any(|v| *v <= 0. || *v > 1e4) {
        return Err(Error::Invalid);
    }
    // RTKLIB stores signed square roots of cross covariance: xy,yz,zx.
    let [x, y, z] = sd.map(|v| v * v);
    let [xy, yz, zx] = cross.map(|v| v * v.abs());
    let a = xy / (x * y).sqrt();
    let b = yz / (y * z).sqrt();
    let c = zx / (z * x).sqrt();
    if [a, b, c]
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 1.000001)
        || 1. + 2. * a * b * c - a * a - b * b - c * c < -1e-6
    {
        return Err(Error::Invalid);
    }
    Ok([[x, xy, zx], [xy, y, yz], [zx, yz, z]])
}
/// Strict 15-column RTKLIB GPST format (XYZ or LLH in decimal degrees); requires
/// a matching field header, never infers the frame from values. LLH rows become
/// ECEF with their ENU covariance rotated. Low-quality epochs remain explicit.
pub fn read(mut reader: impl BufRead, p: Policy) -> Result<Vec<Epoch>, Error> {
    if p.max_epochs == 0
        || p.max_epochs > 1_000_000
        || p.max_bytes == 0
        || p.max_bytes > 512 << 20
        || p.min_satellites < 4
        || !p.max_age_s.is_finite()
        || p.max_age_s < 0.
        || !p.min_fixed_ratio.is_finite()
        || p.min_fixed_ratio < 0.
    {
        return Err(Error::Invalid);
    }
    let mut out = Vec::new();
    let mut bytes = 0u64;
    // Some(true) for LLH columns, Some(false) for ECEF.
    let mut header: Option<bool> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        loop {
            let b = reader.fill_buf().map_err(|_| Error::Io)?;
            if b.is_empty() {
                break;
            }
            let n = b
                .iter()
                .position(|v| *v == b'\n')
                .map_or(b.len(), |v| v + 1);
            bytes = bytes.checked_add(n as u64).ok_or(Error::Limit)?;
            if bytes > p.max_bytes || line.len() + n > 8192 {
                return Err(Error::Limit);
            }
            line.extend_from_slice(&b[..n]);
            let done = b[n - 1] == b'\n';
            reader.consume(n);
            if done {
                break;
            }
        }
        if line.is_empty() {
            break;
        }
        let s = std::str::from_utf8(&line)
            .map_err(|_| Error::Invalid)?
            .trim();
        if s.is_empty() {
            continue;
        }
        if let Some(comment) = s.strip_prefix('%') {
            let t: Vec<_> = comment.split_ascii_whitespace().collect();
            let llh = match t.get(..4) {
                Some(["GPST", "x-ecef(m)", "y-ecef(m)", "z-ecef(m)"]) => Some(false),
                Some(["GPST", "latitude(deg)", "longitude(deg)", "height(m)"]) => Some(true),
                _ => None,
            };
            if llh.is_some() {
                if header.is_some() || !out.is_empty() {
                    return Err(Error::Invalid);
                }
                header = llh;
            }
            continue;
        }
        let Some(llh) = header else {
            return Err(Error::Invalid);
        };
        if out.len() >= p.max_epochs {
            return Err(Error::Limit);
        }
        let t: Vec<_> = s.split_ascii_whitespace().collect();
        if t.len() != 15 {
            return Err(Error::Invalid);
        }
        let time_ns = if t[0].contains('/') {
            calendar_time(t[0], t[1])?
        } else {
            gps_time(t[0].parse().map_err(|_| Error::Time)?, t[1])?
        };
        let v = [number(t[2])?, number(t[3])?, number(t[4])?];
        if llh && (v[0].abs() > 90. || v[1].abs() > 180. || v[2].abs() > 100_000.) {
            return Err(Error::Invalid);
        }
        let ecef = if llh {
            geodetic_to_ecef(v[1], v[0], v[2])
        } else {
            v
        };
        let radius = ecef[0].hypot(ecef[1]).hypot(ecef[2]);
        if !(6_000_000. ..=7_000_000.).contains(&radius) {
            return Err(Error::Invalid);
        }
        let q = t[5].parse::<u8>().map_err(|_| Error::Quality)?;
        let satellites = t[6].parse::<u8>().map_err(|_| Error::Invalid)?;
        let [a, b, c, ab, bc, ca] = [7, 8, 9, 10, 11, 12].map(|i| number(t[i]));
        let cov = if llh {
            // Columns sdn sde sdu sdne sdeu sdun; ENU covariance rotated to ECEF.
            let enu = covariance([b?, a?, c?], [ab?, ca?, bc?])?;
            let r = enu_axes(v[1], v[0]);
            std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    (0..3)
                        .map(|k| (0..3).map(|l| r[k][i] * enu[k][l] * r[l][j]).sum::<f64>())
                        .sum()
                })
            })
        } else {
            covariance([a?, b?, c?], [ab?, bc?, ca?])?
        };
        let age_s = number(t[13])?;
        let ratio = number(t[14])?;
        if ratio < 0. {
            return Err(Error::Invalid);
        }
        let quality = if satellites < p.min_satellites || age_s.abs() > p.max_age_s {
            Quality::Invalid
        } else {
            match q {
                1 if ratio >= p.min_fixed_ratio => Quality::Fixed,
                1 => Quality::Invalid,
                2 => Quality::Float,
                5 => Quality::Standalone,
                0 | 3 | 4 | 6 | 7 => Quality::Invalid,
                _ => return Err(Error::Quality),
            }
        };
        if out.last().is_some_and(|v: &Epoch| v.time_ns >= time_ns) {
            return Err(Error::Time);
        }
        out.push(Epoch {
            time_ns,
            ecef,
            covariance: cov,
            quality,
            satellites,
            age_s,
            ratio,
        });
    }
    if out.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(out)
}
/// Apply externally qualified ECEF-to-project coordinate operation and its
/// local Jacobian (includes unit changes). Lever arm and residual uncertainty
/// must be supplied in project metric axes; they cannot default implicitly.
pub fn camera_fix(
    e: Epoch,
    antenna: [f64; 3],
    jacobian: [[f64; 3]; 3],
    antenna_to_camera: [f64; 3],
    extra_sigma: [f64; 3],
) -> Result<Fix, Error> {
    if !antenna
        .iter()
        .chain(antenna_to_camera.iter())
        .chain(jacobian.iter().flatten())
        .all(|v| v.is_finite())
        || !extra_sigma.iter().all(|v| v.is_finite() && *v >= 0.)
    {
        return Err(Error::Invalid);
    }
    let center = std::array::from_fn(|i| antenna[i] + antenna_to_camera[i]);
    let mut sigma_m = [0.; 3];
    for i in 0..3 {
        let j = jacobian[i];
        let v = (0..3)
            .map(|a| {
                (0..3)
                    .map(|b| j[a] * e.covariance[a][b] * j[b])
                    .sum::<f64>()
            })
            .sum::<f64>();
        if !v.is_finite() || v <= 0. {
            return Err(Error::Invalid);
        }
        sigma_m[i] = v.sqrt() + extra_sigma[i];
    }
    if !center.iter().chain(sigma_m.iter()).all(|v| v.is_finite()) {
        return Err(Error::Invalid);
    }
    Ok(Fix {
        time_ns: e.time_ns,
        center,
        sigma_m,
        quality: e.quality,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Policy {
        Policy {
            max_epochs: 10,
            max_bytes: 4096,
            min_satellites: 6,
            max_age_s: 2.,
            min_fixed_ratio: 3.,
        }
    }
    #[test]
    fn exact_gps_nanoseconds() {
        assert_eq!(gps_time(1, "0.000000001").unwrap(), 604800000000001);
        assert!(gps_time(1, "604800").is_err());
        assert!(gps_time(1, "0.1234567891").is_err());
    }
    #[test]
    fn reads_fixed_ecef_and_rejects_bad_frame() {
        let s="% GPST x-ecef(m) y-ecef(m) z-ecef(m) Q ns sdx(m) sdy(m) sdz(m) sdxy(m) sdyz(m) sdzx(m) age(s) ratio\n2400 100.001 6378137 0 0 1 12 0.01 0.02 0.03 -0.005 0 0 0.2 4\n";
        let q = read(s.as_bytes(), p()).unwrap();
        assert_eq!(q[0].quality, Quality::Fixed);
        assert!(q[0].covariance[0][1] < 0.);
        assert!(read(s.replace("x-ecef(m)", "latitude(deg)").as_bytes(), p()).is_err());
    }
    #[test]
    fn calendar_gpst_and_llh_rows() {
        // GPS week 2048 began 2019-04-07 00:00:00 GPST.
        assert_eq!(
            calendar_time("2019/04/07", "00:00:00").unwrap(),
            gps_time(2048, "0").unwrap()
        );
        assert_eq!(
            calendar_time("2019/04/09", "01:02:03.25").unwrap(),
            gps_time(2048, "176523.25").unwrap()
        );
        assert_eq!(calendar_time("1980/01/06", "00:00:00").unwrap(), 0);
        for (d, t) in [
            ("1980/01/05", "23:59:59"),
            ("2019/13/01", "00:00:00"),
            ("2019/04/07", "00:00:60"),
            ("2019/04/07", "24:00:00"),
        ] {
            assert!(calendar_time(d, t).is_err(), "{d} {t}");
        }
        let s = "% GPST latitude(deg) longitude(deg) height(m) Q ns sdn(m) sde(m) sdu(m) sdne(m) sdeu(m) sdun(m) age(s) ratio\n2019/04/07 00:00:01.200 21.0 105.8 30.5 1 12 0.02 0.01 0.03 0 0 0 0.2 4\n";
        let e = read(s.as_bytes(), p()).unwrap()[0];
        assert_eq!(e.time_ns, gps_time(2048, "1.2").unwrap());
        let x = geodetic_to_ecef(105.8, 21.0, 30.5);
        assert!((0..3).all(|i| (e.ecef[i] - x[i]).abs() < 1e-6));
        // Back to ENU: sde 1 cm, sdn 2 cm, sdu 3 cm.
        let r = enu_axes(105.8, 21.0);
        let var = |k: usize| {
            (0..3)
                .map(|i| {
                    (0..3)
                        .map(|j| r[k][i] * e.covariance[i][j] * r[k][j])
                        .sum::<f64>()
                })
                .sum::<f64>()
        };
        assert!(
            (var(0).sqrt() - 0.01).abs() < 1e-9
                && (var(1).sqrt() - 0.02).abs() < 1e-9
                && (var(2).sqrt() - 0.03).abs() < 1e-9
        );
        assert!(read(s.replace("GPST", "UTC").as_bytes(), p()).is_err());
    }
}
