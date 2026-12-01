use super::super::codec::Geom;

// GeoPackage headers and their embedded WKB have independent byte orders.
struct Reader<'a> {
    bytes: &'a [u8],
    little: bool,
}
impl Reader<'_> {
    fn word(&mut self, message: &str) -> Result<u32, String> {
        let (b, rest) = self.bytes.split_at_checked(4).ok_or(message)?;
        self.bytes = rest;
        let n = b.try_into().unwrap();
        Ok(if self.little {
            u32::from_le_bytes(n)
        } else {
            u32::from_be_bytes(n)
        })
    }
    fn points(&mut self, count: usize) -> Result<Vec<[f64; 2]>, String> {
        if count > self.bytes.len() / 16 {
            return Err("Truncated WKB point".into());
        }
        let (points, rest) = self.bytes.split_at(count * 16);
        self.bytes = rest;
        let coordinate = |bytes: &[u8]| {
            let digits = bytes.try_into().unwrap();
            if self.little {
                f64::from_le_bytes(digits)
            } else {
                f64::from_be_bytes(digits)
            }
        };
        points
            .chunks_exact(16)
            .map(|pair| {
                let xy = [coordinate(&pair[..8]), coordinate(&pair[8..])];
                if xy.iter().all(|v| v.is_finite()) {
                    Ok(xy)
                } else {
                    Err("Non-finite coordinate".into())
                }
            })
            .collect()
    }
}

pub(super) fn decode(blob: &[u8]) -> Result<(i32, Option<Geom>), String> {
    if blob.len() < 8 || &blob[..2] != b"GP" {
        return Err("Invalid GeoPackage geometry header".into());
    }
    let flags = blob[3];
    if flags & 16 != 0 {
        return Err("Empty geometry is not supported".into());
    }
    let envelope = match (flags >> 1) & 7 {
        0 => 0,
        1 => 32,
        2 | 3 => 48,
        4 => 64,
        _ => return Err("Invalid GeoPackage envelope indicator".into()),
    };
    let raw = blob[4..8].try_into().unwrap();
    let srid = if flags & 1 == 1 {
        i32::from_le_bytes(raw)
    } else {
        i32::from_be_bytes(raw)
    };
    let wkb = blob
        .get(8 + envelope..)
        .filter(|s| s.len() >= 5)
        .ok_or("Truncated WKB geometry")?;
    let mut r = Reader {
        bytes: &wkb[1..],
        little: wkb[0] == 1,
    };
    let kind = r.word("Truncated WKB geometry")?;
    if kind >= 1000 {
        return Ok((srid, None));
    }
    let geom = match kind {
        1 => Geom::Point(r.points(1)?[0]),
        2 => {
            let n = r.word("Truncated WKB linestring")?;
            if n < 2 {
                return Err("Empty or degenerate linestring".into());
            }
            Geom::Line(r.points(n as usize)?)
        }
        3 => {
            let n = r.word("Truncated WKB polygon")?;
            if n == 0 {
                return Err("Empty polygon".into());
            }
            let mut rings = Vec::new();
            for _ in 0..n {
                let size = r.word("Truncated WKB ring")?;
                if size < 4 {
                    return Err("Invalid polygon ring".into());
                }
                rings.push(r.points(size as usize)?);
            }
            Geom::Polygon(rings)
        }
        _ => return Err(format!("Unsupported WKB geometry type {kind}")),
    };
    Ok((srid, Some(geom)))
}
