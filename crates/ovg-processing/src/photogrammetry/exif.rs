//! Bounded JPEG APP1 EXIF/TIFF metadata reader. GPS is a position hint only;
//! altitude datum, RTK fix, uncertainty and PPK must not be inferred.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gps {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: Option<f64>,
}
/// The physical camera as the photo names it, to group shared intrinsics.
/// Absent or unreadable values are `None` and never fail the image.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Sensor {
    pub make: Option<String>,
    pub model: Option<String>,
    /// FocalLength in 0.1 mm, rounded so float noise does not split one lens.
    pub focal_dmm: Option<u32>,
    pub focal_35mm: Option<u16>,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub orientation: Option<u16>,
    pub gps: Option<Gps>,
    /// DateTimeOriginal + SubSecTimeOriginal read as if the camera clock were UTC,
    /// nanoseconds since 1970. Zone and clock offset are unknown here.
    pub captured_ns: Option<i64>,
    /// Why the capture time (or the Exif IFD holding it) was unreadable; the
    /// time is then missing while GPS and orientation are still returned.
    pub captured_error: Option<Error>,
    pub sensor: Sensor,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Truncated,
    Limit,
}
struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}
impl<'a> Tiff<'a> {
    fn bytes(&self, off: usize, n: usize) -> Result<&'a [u8], Error> {
        self.b
            .get(off..off.checked_add(n).ok_or(Error::Limit)?)
            .ok_or(Error::Truncated)
    }
    fn u16(&self, off: usize) -> Result<u16, Error> {
        let a = self.bytes(off, 2)?.try_into().map_err(|_| Error::Invalid)?;
        Ok(if self.le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    }
    fn u32(&self, off: usize) -> Result<u32, Error> {
        let a = self.bytes(off, 4)?.try_into().map_err(|_| Error::Invalid)?;
        Ok(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }
    fn entries(&self, off: usize) -> Result<Vec<(u16, usize)>, Error> {
        let n = self.u16(off)? as usize;
        if n > 512 {
            return Err(Error::Limit);
        }
        self.bytes(off.checked_add(2).ok_or(Error::Limit)?, n * 12 + 4)?;
        let mut out = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..n {
            let p = off + 2 + i * 12;
            let tag = self.u16(p)?;
            if !seen.insert(tag) {
                return Err(Error::Invalid);
            }
            out.push((tag, p));
        }
        Ok(out)
    }
    fn field(&self, p: usize, kind: u16, count: u32) -> Result<usize, Error> {
        if self.u16(p + 2)? != kind || self.u32(p + 4)? != count {
            return Err(Error::Invalid);
        }
        let size = match kind {
            1 | 2 => 1usize,
            3 => 2,
            4 => 4,
            5 => 8,
            _ => return Err(Error::Invalid),
        };
        let len = size.checked_mul(count as usize).ok_or(Error::Limit)?;
        let off = if len <= 4 {
            p + 8
        } else {
            self.u32(p + 8)? as usize
        };
        self.bytes(off, len)?;
        Ok(off)
    }
    fn ascii(&self, p: usize, max: u32) -> Result<&'a [u8], Error> {
        let count = self.u32(p + 4)?;
        if self.u16(p + 2)? != 2 || count == 0 || count > max {
            return Err(Error::Invalid);
        }
        let b = self.bytes(self.field(p, 2, count)?, count as usize)?;
        Ok(&b[..b.iter().position(|v| *v == 0).unwrap_or(b.len())])
    }
    /// Trimmed identity text; unreadable or empty counts as absent.
    fn text(&self, p: usize) -> Option<String> {
        let s = String::from_utf8_lossy(self.ascii(p, 256).ok()?)
            .trim()
            .to_owned();
        (!s.is_empty()).then_some(s)
    }
    fn rational(&self, off: usize) -> Result<f64, Error> {
        let n = self.u32(off)?;
        let d = self.u32(off + 4)?;
        if d == 0 {
            return Err(Error::Invalid);
        }
        Ok(f64::from(n) / f64::from(d))
    }
    fn coord(&self, p: usize, max: f64) -> Result<f64, Error> {
        let off = self.field(p, 5, 3)?;
        let d = self.rational(off)?;
        let m = self.rational(off + 8)?;
        let s = self.rational(off + 16)?;
        let value = d + m / 60. + s / 3600.;
        if d > max || m >= 60. || s >= 60. || value > max {
            return Err(Error::Invalid);
        }
        Ok(value)
    }
}
pub fn parse_tiff(bytes: &[u8]) -> Result<Metadata, Error> {
    if bytes.len() > 65533 {
        return Err(Error::Limit);
    }
    let le = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(Error::Invalid),
    };
    let t = Tiff { b: bytes, le };
    if t.u16(2)? != 42 {
        return Err(Error::Invalid);
    }
    let off = t.u32(4)? as usize;
    if off < 8 {
        return Err(Error::Invalid);
    }
    let mut out = Metadata::default();
    let mut gps = None;
    let mut sub = None;
    for (tag, p) in t.entries(off)? {
        match tag {
            0x0112 => {
                let v = t.u16(t.field(p, 3, 1)?)?;
                if !(1..=8).contains(&v) {
                    return Err(Error::Invalid);
                }
                out.orientation = Some(v);
            }
            0x010f => out.sensor.make = t.text(p),
            0x0110 => out.sensor.model = t.text(p),
            0x8825 => gps = Some(t.u32(t.field(p, 4, 1)?)? as usize),
            0x8769 => sub = Some(t.field(p, 4, 1).and_then(|v| t.u32(v))),
            _ => {}
        }
    }
    // A malformed Exif IFD or clock loses only the capture time (FR-002).
    if let Some(ptr) = sub {
        if let Err(e) = ptr.and_then(|e| exif_ifd(&t, e as usize, off, &mut out)) {
            out.captured_error = Some(e);
        }
    }
    if let Some(g) = gps {
        if g < 8 || g == off {
            return Err(Error::Invalid);
        }
        let (mut lat, mut lon, mut ns, mut ew, mut alt, mut alt_ref) =
            (None, None, None, None, None, None);
        for (tag, p) in t.entries(g)? {
            match tag {
                1 => {
                    let b = t.bytes(t.field(p, 2, 2)?, 2)?;
                    if b[1] != 0 || !matches!(b[0], b'N' | b'S') {
                        return Err(Error::Invalid);
                    }
                    ns = Some(b[0]);
                }
                2 => lat = Some(t.coord(p, 90.)?),
                3 => {
                    let b = t.bytes(t.field(p, 2, 2)?, 2)?;
                    if b[1] != 0 || !matches!(b[0], b'E' | b'W') {
                        return Err(Error::Invalid);
                    }
                    ew = Some(b[0]);
                }
                4 => lon = Some(t.coord(p, 180.)?),
                5 => {
                    let v = t.bytes(t.field(p, 1, 1)?, 1)?[0];
                    if v > 1 {
                        return Err(Error::Invalid);
                    }
                    alt_ref = Some(v);
                }
                6 => alt = Some(t.rational(t.field(p, 5, 1)?)?),
                _ => {}
            }
        }
        if let (Some(lat), Some(lon), Some(ns), Some(ew)) = (lat, lon, ns, ew) {
            out.gps = Some(Gps {
                latitude: if ns == b'S' { -lat } else { lat },
                longitude: if ew == b'W' { -lon } else { lon },
                altitude_m: alt.zip(alt_ref).map(|(a, r)| if r == 1 { -a } else { a }),
            });
        }
    }
    Ok(out)
}
/// Exif sub-IFD at `e`: focal lengths (best effort) and DateTimeOriginal
/// (+ SubSecTimeOriginal), whose error is returned.
fn exif_ifd(t: &Tiff<'_>, e: usize, ifd0: usize, out: &mut Metadata) -> Result<(), Error> {
    if e < 8 || e == ifd0 {
        return Err(Error::Invalid);
    }
    let (mut time, mut frac) = (None, None);
    for (tag, p) in t.entries(e)? {
        match tag {
            0x9003 => time = Some(t.ascii(p, 20)),
            0x9291 => frac = Some(t.ascii(p, 10)),
            0x920a => {
                out.sensor.focal_dmm = t
                    .field(p, 5, 1)
                    .and_then(|o| t.rational(o))
                    .ok()
                    .filter(|f| *f > 0. && *f < 10_000.)
                    .map(|f| (f * 10.).round() as u32)
            }
            0xa405 => {
                out.sensor.focal_35mm = t
                    .field(p, 3, 1)
                    .and_then(|o| t.u16(o))
                    .ok()
                    .filter(|v| *v > 0)
            }
            _ => {}
        }
    }
    if let Some(time) = time {
        out.captured_ns = Some(capture_ns(time?, frac.transpose()?.unwrap_or(b""))?);
    }
    Ok(())
}
/// "YYYY:MM:DD HH:MM:SS" plus decimal sub-second digits; no zone, no leap seconds.
fn capture_ns(time: &[u8], frac: &[u8]) -> Result<i64, Error> {
    let b = time;
    if b.len() != 19
        || b[4] != b':'
        || b[7] != b':'
        || b[10] != b' '
        || b[13] != b':'
        || b[16] != b':'
    {
        return Err(Error::Invalid);
    }
    let n = |r: std::ops::Range<usize>| -> Result<i64, Error> {
        b[r].iter().try_fold(0i64, |v, c| {
            c.is_ascii_digit()
                .then(|| v * 10 + i64::from(c - b'0'))
                .ok_or(Error::Invalid)
        })
    };
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, s) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1970..=2200).contains(&y)
        || !(1..=12).contains(&mo)
        || d < 1
        || d > month_days[mo as usize - 1]
        || h > 23
        || mi > 59
        || s > 59
    {
        return Err(Error::Invalid);
    }
    // Days from civil date (proleptic Gregorian, Hinnant's algorithm).
    let yy = if mo <= 2 { y - 1 } else { y };
    let (era, yoe) = (yy.div_euclid(400), yy.rem_euclid(400));
    let doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let digits = frac.strip_suffix(b" ").unwrap_or(frac);
    if digits.len() > 9 || !digits.iter().all(u8::is_ascii_digit) {
        return Err(Error::Invalid);
    }
    let nanos = digits
        .iter()
        .chain(std::iter::repeat(&b'0'))
        .take(9)
        .fold(0i64, |v, c| v * 10 + i64::from(c - b'0'));
    Ok((days * 86400 + h * 3600 + mi * 60 + s) * 1_000_000_000 + nanos)
}
/// Search only the bounded prefix before Start of Scan. Missing EXIF is normal.
pub fn jpeg(bytes: &[u8], max_header: usize) -> Result<Option<Metadata>, Error> {
    app1(bytes, max_header, b"Exif\0\0")?
        .map(parse_tiff)
        .transpose()
}
/// Payload of the first APP1 segment starting with `prefix`, searched only in
/// the bounded prefix before Start of Scan. A missing segment is normal.
pub(crate) fn app1<'a>(
    bytes: &'a [u8],
    max_header: usize,
    prefix: &[u8],
) -> Result<Option<&'a [u8]>, Error> {
    if max_header == 0 || max_header > 4 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let b = &bytes[..bytes.len().min(max_header)];
    if b.get(..2) != Some(&[0xff, 0xd8][..]) {
        return Err(Error::Invalid);
    }
    let mut p = 2usize;
    while p < b.len() {
        if b[p] != 0xff {
            return Err(Error::Invalid);
        }
        while b.get(p) == Some(&0xff) {
            p += 1;
        }
        let marker = *b.get(p).ok_or(Error::Truncated)?;
        p += 1;
        if marker == 0xda || marker == 0xd9 {
            return Ok(None);
        }
        if marker == 0x01 {
            continue;
        }
        if marker == 0 || marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
            return Err(Error::Invalid);
        }
        let len = b.get(p..p + 2).ok_or(Error::Truncated)?;
        let n = u16::from_be_bytes([len[0], len[1]]) as usize;
        if n < 2 {
            return Err(Error::Invalid);
        }
        let end = p.checked_add(n).ok_or(Error::Limit)?;
        let seg = b.get(p + 2..end).ok_or(Error::Truncated)?;
        if marker == 0xe1 && seg.starts_with(prefix) {
            return Ok(Some(&seg[prefix.len()..]));
        }
        p = end;
    }
    Err(Error::Truncated)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn orientation() -> Vec<u8> {
        vec![
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ]
    }
    #[test]
    fn orientation_and_jpeg_app1() {
        let t = orientation();
        assert_eq!(parse_tiff(&t).unwrap().orientation, Some(6));
        let mut j = vec![0xff, 0xd8, 0xff, 0xe1];
        j.extend(((t.len() + 8) as u16).to_be_bytes());
        j.extend(b"Exif\0\0");
        j.extend(t);
        assert_eq!(jpeg(&j, 1024).unwrap().unwrap().orientation, Some(6));
    }
    #[test]
    fn missing_and_truncated() {
        assert_eq!(jpeg(&[0xff, 0xd8, 0xff, 0xda], 100), Ok(None));
        assert_eq!(parse_tiff(&orientation()[..10]), Err(Error::Truncated));
    }
    #[test]
    fn gps_signed_coordinates() {
        let mut b = vec![0u8; 160];
        b[..8].copy_from_slice(b"II\x2a\0\x08\0\0\0");
        fn w16(b: &mut [u8], p: usize, n: u16) {
            b[p..p + 2].copy_from_slice(&n.to_le_bytes());
        }
        fn w32(b: &mut [u8], p: usize, n: u32) {
            b[p..p + 4].copy_from_slice(&n.to_le_bytes());
        }
        fn e(b: &mut [u8], p: usize, tag: u16, kind: u16, n: u32, v: u32) {
            w16(b, p, tag);
            w16(b, p + 2, kind);
            w32(b, p + 4, n);
            w32(b, p + 8, v);
        }
        w16(&mut b, 8, 1);
        e(&mut b, 10, 0x8825, 4, 1, 26);
        w16(&mut b, 26, 4);
        e(&mut b, 28, 1, 2, 2, u32::from(b'S'));
        e(&mut b, 40, 2, 5, 3, 80);
        e(&mut b, 52, 3, 2, 2, u32::from(b'E'));
        e(&mut b, 64, 4, 5, 3, 104);
        for (i, n) in [10, 30, 0, 106, 15, 0].into_iter().enumerate() {
            w32(&mut b, 80 + i * 8, n);
            w32(&mut b, 84 + i * 8, 1);
        }
        let g = parse_tiff(&b).unwrap().gps.unwrap();
        assert_eq!(g.latitude, -10.5);
        assert_eq!(g.longitude, 106.25);
        assert_eq!(g.altitude_m, None);
    }
}
#[cfg(test)]
mod capture_tests {
    use super::*;
    #[test]
    fn capture_time_with_subseconds_and_rejects_bad_dates() {
        let mut b = vec![0u8; 80];
        b[..8].copy_from_slice(b"II\x2a\0\x08\0\0\0");
        let e = |b: &mut [u8], p: usize, tag: u16, kind: u16, n: u32, v: &[u8]| {
            b[p..p + 2].copy_from_slice(&tag.to_le_bytes());
            b[p + 2..p + 4].copy_from_slice(&kind.to_le_bytes());
            b[p + 4..p + 8].copy_from_slice(&n.to_le_bytes());
            b[p + 8..p + 8 + v.len()].copy_from_slice(v);
        };
        b[8] = 1;
        e(&mut b, 10, 0x8769, 4, 1, &26u32.to_le_bytes());
        b[26] = 2;
        e(&mut b, 28, 0x9003, 2, 20, &60u32.to_le_bytes());
        e(&mut b, 40, 0x9291, 2, 4, b"250\0");
        b[60..80].copy_from_slice(b"2024:03:01 10:20:30\0");
        let m = parse_tiff(&b).unwrap();
        assert_eq!(
            (m.captured_ns, m.captured_error),
            (
                Some((1_709_251_200 + 37_230) * 1_000_000_000 + 250_000_000),
                None
            )
        );
        b[60..80].copy_from_slice(b"2023:02:29 10:20:30\0");
        let m = parse_tiff(&b).unwrap();
        assert_eq!(
            (m.captured_ns, m.captured_error),
            (None, Some(Error::Invalid))
        );
    }
    #[test]
    fn bad_capture_time_keeps_gps_and_orientation() {
        let mut b = vec![0u8; 202];
        b[..8].copy_from_slice(b"II\x2a\0\x08\0\0\0");
        let e = |b: &mut [u8], p: usize, tag: u16, kind: u16, n: u32, v: &[u8]| {
            b[p..p + 2].copy_from_slice(&tag.to_le_bytes());
            b[p + 2..p + 4].copy_from_slice(&kind.to_le_bytes());
            b[p + 4..p + 8].copy_from_slice(&n.to_le_bytes());
            b[p + 8..p + 8 + v.len()].copy_from_slice(v);
        };
        b[8] = 3;
        e(&mut b, 10, 0x0112, 3, 1, &6u16.to_le_bytes());
        e(&mut b, 22, 0x8769, 4, 1, &50u32.to_le_bytes());
        e(&mut b, 34, 0x8825, 4, 1, &100u32.to_le_bytes());
        b[50] = 2;
        e(&mut b, 52, 0x9003, 2, 20, &80u32.to_le_bytes());
        e(&mut b, 64, 0x9291, 2, 4, b"250\0");
        b[80..100].copy_from_slice(b"0000:00:00 00:00:00\0");
        b[100] = 4;
        e(&mut b, 102, 1, 2, 2, b"N\0");
        e(&mut b, 114, 2, 5, 3, &154u32.to_le_bytes());
        e(&mut b, 126, 3, 2, 2, b"E\0");
        e(&mut b, 138, 4, 5, 3, &178u32.to_le_bytes());
        for (i, v) in [21u32, 0, 0, 105, 30, 0].into_iter().enumerate() {
            b[154 + i * 8..158 + i * 8].copy_from_slice(&v.to_le_bytes());
            b[158 + i * 8..162 + i * 8].copy_from_slice(&1u32.to_le_bytes());
        }
        let check = |b: &[u8]| {
            let m = parse_tiff(b).unwrap();
            assert_eq!(
                (m.orientation, m.captured_ns, m.captured_error),
                (Some(6), None, Some(Error::Invalid))
            );
            assert_eq!(m.gps.map(|g| (g.latitude, g.longitude)), Some((21., 105.5)));
        };
        check(&b);
        // A valid date with malformed sub-seconds, then a broken Exif pointer type.
        b[80..100].copy_from_slice(b"2024:03:01 10:20:30\0");
        e(&mut b, 64, 0x9291, 2, 4, b"2x5\0");
        check(&b);
        e(&mut b, 22, 0x8769, 3, 1, &50u32.to_le_bytes());
        check(&b);
    }
    #[test]
    fn camera_identity_for_intrinsics_groups() {
        let mut b = vec![0u8; 96];
        b[..8].copy_from_slice(b"II\x2a\0\x08\0\0\0");
        let e = |b: &mut [u8], p: usize, tag: u16, kind: u16, n: u32, v: &[u8]| {
            b[p..p + 2].copy_from_slice(&tag.to_le_bytes());
            b[p + 2..p + 4].copy_from_slice(&kind.to_le_bytes());
            b[p + 4..p + 8].copy_from_slice(&n.to_le_bytes());
            b[p + 8..p + 8 + v.len()].copy_from_slice(v);
        };
        b[8] = 3;
        e(&mut b, 10, 0x010f, 2, 4, b"DJI\0");
        e(&mut b, 22, 0x0110, 2, 8, &50u32.to_le_bytes());
        e(&mut b, 34, 0x8769, 4, 1, &58u32.to_le_bytes());
        b[50..58].copy_from_slice(b"FC6310R\0");
        b[58] = 2;
        e(&mut b, 60, 0x920a, 5, 1, &88u32.to_le_bytes());
        e(&mut b, 72, 0xa405, 3, 1, &24u16.to_le_bytes());
        b[88..92].copy_from_slice(&8800u32.to_le_bytes());
        b[92..96].copy_from_slice(&1000u32.to_le_bytes());
        let m = parse_tiff(&b).unwrap();
        assert_eq!(
            (m.sensor, m.captured_error),
            (
                Sensor {
                    make: Some("DJI".into()),
                    model: Some("FC6310R".into()),
                    focal_dmm: Some(88),
                    focal_35mm: Some(24),
                },
                None
            )
        );
    }
}
